use crate::AppState;
use parking_lot::Mutex;
use souvlaki::{
    MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig,
    SeekDirection,
};
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

thread_local! {
    /// OS media transport handle (`MPNowPlayingInfoCenter` / `MPRemoteCommandCenter` on macOS,
    /// `SystemMediaTransportControls` on Windows) owned strictly by the main UI thread so
    /// Cocoa / Win32 thread-affinity invariants hold without `unsafe impl Send`.
    static MAIN_MEDIA_CONTROLS: RefCell<Option<MediaControls>> = const { RefCell::new(None) };
}

#[derive(Debug, Clone, Default)]
struct CachedNowPlaying {
    title: String,
    artist: Option<String>,
    playing: bool,
    paused: bool,
    position_sec: f64,
    duration_sec: f64,
}

pub struct OsMediaControlsManager {
    app: AppHandle,
    cached: Mutex<CachedNowPlaying>,
}

impl OsMediaControlsManager {
    /// Must be invoked on the main UI thread during Tauri `.setup(...)`.
    pub fn init_on_main_thread(app: AppHandle, main_hwnd: isize) -> Arc<Self> {
        let hwnd = if cfg!(target_os = "windows") && main_hwnd != 0 {
            Some(main_hwnd as *mut c_void)
        } else {
            None
        };
        let config = PlatformConfig {
            dbus_name: "lumina_emby_player",
            display_name: "Lumina",
            hwnd,
        };

        match MediaControls::new(config) {
            Ok(mut controls) => {
                let app_for_cb = app.clone();
                if let Err(err) = controls.attach(move |event| {
                    handle_os_media_event(&app_for_cb, event);
                }) {
                    eprintln!("[Lumina] Failed attaching OS media controls handler: {err:?}");
                }
                MAIN_MEDIA_CONTROLS.with(|cell| {
                    *cell.borrow_mut() = Some(controls);
                });
            }
            Err(err) => {
                eprintln!("[Lumina] OS media controls unavailable in current session: {err:?}");
            }
        }

        Arc::new(Self {
            app,
            cached: Mutex::new(CachedNowPlaying::default()),
        })
    }

    pub fn set_now_playing_metadata(
        &self,
        title: String,
        artist: Option<String>,
        duration_sec: f64,
    ) {
        let clean_title = title.trim().to_string();
        if clean_title.is_empty() {
            return;
        }
        let clean_artist = artist
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty());
        let dur_clean = if duration_sec.is_finite() && duration_sec > 0.5 {
            duration_sec
        } else {
            0.0
        };

        {
            let mut guard = self.cached.lock();
            guard.title = clean_title.clone();
            guard.artist = clean_artist.clone();
            guard.duration_sec = dur_clean;
            guard.playing = true;
            guard.paused = false;
            guard.position_sec = 0.0;
        }

        let _ = self.app.run_on_main_thread(move || {
            MAIN_MEDIA_CONTROLS.with(|cell| {
                if let Some(ctrl) = cell.borrow_mut().as_mut() {
                    let _ = ctrl.set_metadata(MediaMetadata {
                        title: Some(&clean_title),
                        artist: clean_artist.as_deref(),
                        album: Some("Lumina"),
                        cover_url: None,
                        duration: if dur_clean > 0.5 {
                            Some(Duration::from_secs_f64(dur_clean))
                        } else {
                            None
                        },
                    });
                    let _ = ctrl.set_playback(MediaPlayback::Playing {
                        progress: Some(MediaPosition(Duration::ZERO)),
                    });
                }
            });
        });
    }

    pub fn sync_playback_progress(
        &self,
        playing: bool,
        paused: bool,
        position_sec: f64,
        duration_sec: f64,
    ) {
        if !playing {
            let was_playing = self.cached.lock().playing;
            if was_playing {
                self.clear_now_playing();
            }
            return;
        }

        let pos_clean = if position_sec.is_finite() && position_sec > 0.0 {
            position_sec
        } else {
            0.0
        };
        let dur_clean = if duration_sec.is_finite() && duration_sec > 0.5 {
            duration_sec
        } else {
            0.0
        };

        let mut refresh_meta: Option<(String, Option<String>, f64)> = None;
        {
            let mut guard = self.cached.lock();
            let state_changed = !guard.playing || guard.paused != paused;
            let dur_newly_probed =
                dur_clean > 0.5 && (dur_clean - guard.duration_sec).abs() > 1.0;
            let pos_jumped = (pos_clean - guard.position_sec).abs() >= 4.0;

            if !state_changed && !dur_newly_probed && !pos_jumped {
                return;
            }

            guard.playing = true;
            guard.paused = paused;
            guard.position_sec = pos_clean;
            if dur_newly_probed {
                guard.duration_sec = dur_clean;
                if !guard.title.is_empty() {
                    refresh_meta =
                        Some((guard.title.clone(), guard.artist.clone(), guard.duration_sec));
                }
            }
        }

        let _ = self.app.run_on_main_thread(move || {
            MAIN_MEDIA_CONTROLS.with(|cell| {
                if let Some(ctrl) = cell.borrow_mut().as_mut() {
                    if let Some((t, a, d)) = refresh_meta {
                        let _ = ctrl.set_metadata(MediaMetadata {
                            title: Some(&t),
                            artist: a.as_deref(),
                            album: Some("Lumina"),
                            cover_url: None,
                            duration: if d > 0.5 {
                                Some(Duration::from_secs_f64(d))
                            } else {
                                None
                            },
                        });
                    }
                    let progress = Some(MediaPosition(Duration::from_secs_f64(pos_clean)));
                    let playback = if paused {
                        MediaPlayback::Paused { progress }
                    } else {
                        MediaPlayback::Playing { progress }
                    };
                    let _ = ctrl.set_playback(playback);
                }
            });
        });
    }

    pub fn clear_now_playing(&self) {
        {
            let mut guard = self.cached.lock();
            *guard = CachedNowPlaying::default();
        }
        let _ = self.app.run_on_main_thread(|| {
            MAIN_MEDIA_CONTROLS.with(|cell| {
                if let Some(ctrl) = cell.borrow_mut().as_mut() {
                    let _ = ctrl.set_playback(MediaPlayback::Stopped);
                }
            });
        });
    }
}

fn handle_os_media_event(app: &AppHandle, event: MediaControlEvent) {
    let Some(st) = app.try_state::<AppState>() else {
        return;
    };

    match event {
        MediaControlEvent::Play => {
            let is_playing = st.mpv.state.lock().playing;
            if is_playing && st.mpv.set_prop_flag("pause", false).is_ok() {
                let (playing, paused, pos, dur) = {
                    let mut g = st.mpv.state.lock();
                    g.paused = false;
                    (g.playing, g.paused, g.time_pos, g.duration)
                };
                st.media_controls
                    .sync_playback_progress(playing, paused, pos, dur);
            }
        }
        MediaControlEvent::Pause => {
            let is_playing = st.mpv.state.lock().playing;
            if is_playing && st.mpv.set_prop_flag("pause", true).is_ok() {
                let (playing, paused, pos, dur) = {
                    let mut g = st.mpv.state.lock();
                    g.paused = true;
                    (g.playing, g.paused, g.time_pos, g.duration)
                };
                st.media_controls
                    .sync_playback_progress(playing, paused, pos, dur);
            }
        }
        MediaControlEvent::Toggle => {
            let (playing, curr_paused) = {
                let g = st.mpv.state.lock();
                (g.playing, g.paused)
            };
            if playing {
                let next = !curr_paused;
                if st.mpv.set_prop_flag("pause", next).is_ok() {
                    let (now_playing, now_paused, pos, dur) = {
                        let mut g = st.mpv.state.lock();
                        g.paused = next;
                        (g.playing, g.paused, g.time_pos, g.duration)
                    };
                    st.media_controls
                        .sync_playback_progress(now_playing, now_paused, pos, dur);
                }
            }
        }
        MediaControlEvent::Next => {
            let _ = app.emit("os-media-next", ());
        }
        MediaControlEvent::Previous => {
            let _ = app.emit("os-media-previous", ());
        }
        MediaControlEvent::Stop => {
            let _ = app.emit("os-media-stop", ());
        }
        MediaControlEvent::Seek(direction) => {
            let delta = match direction {
                SeekDirection::Forward => "10",
                SeekDirection::Backward => "-10",
            };
            let _ = st.mpv.command(&["seek", delta, "relative", "exact"]);
        }
        MediaControlEvent::SeekBy(direction, duration) => {
            let sec = duration.as_secs_f64().max(0.5);
            let signed = match direction {
                SeekDirection::Forward => sec,
                SeekDirection::Backward => -sec,
            };
            let _ = st
                .mpv
                .command(&["seek", &format!("{signed:.3}"), "relative", "exact"]);
        }
        MediaControlEvent::SetPosition(MediaPosition(pos)) => {
            let target = pos.as_secs_f64().max(0.0);
            let _ = st
                .mpv
                .command(&["seek", &format!("{target:.3}"), "absolute", "exact"]);
        }
        MediaControlEvent::Raise => {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }
        _ => {}
    }
}
