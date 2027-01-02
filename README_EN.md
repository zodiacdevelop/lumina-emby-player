<div align="center">
  <img src="public/app-icon.png" width="96" height="96" alt="Lumina Icon" />
  <h1>Lumina</h1>
  <p>Native HDR / XDR Cross-Platform Media Player for Windows · macOS · iOS / iPadOS · tvOS · Android / Android TV<br/>(Emby · Jellyfin · OpenList / Alist v3 · WebDAV · Pure-Rust SMBv2/v3 · Live TV)</p>

  <p>
    <strong><a href="README.md">简体中文</a></strong> · <strong>English</strong>
  </p>

  <p>
    <a href="https://github.com/zodiacdevelop/lumina-emby-player/actions/workflows/build.yml">
      <img src="https://github.com/zodiacdevelop/lumina-emby-player/actions/workflows/build.yml/badge.svg" alt="Build Windows & macOS Release" />
    </a>
    <a href="https://github.com/zodiacdevelop/lumina-emby-player/actions/workflows/mobile-tv.yml">
      <img src="https://github.com/zodiacdevelop/lumina-emby-player/actions/workflows/mobile-tv.yml/badge.svg" alt="Build Mobile & TV Clients" />
    </a>
    <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20iOS%20%7C%20tvOS%20%7C%20Android%20%26%20TV-27272a" alt="Platform" />
    <img src="https://img.shields.io/badge/stack-Rust%20%C2%B7%20UniFFI%20%C2%B7%20Tauri%20v2%20%C2%B7%20libmpv-27272a" alt="Tech Stack" />
    <a href="LICENSE">
      <img src="https://img.shields.io/badge/license-Apache--2.0-27272a" alt="License: Apache-2.0" />
    </a>
  </p>
</div>

---

## Overview

**Lumina** is a native, high-dynamic-range media player inspired by Infuse, SenPlayer, and IINA, powered by a shared, zero-UI Rust core (**`lumina-core`**) and Mozilla UniFFI (**`lumina-ffi`**):

- **Desktop (`Windows 10/11` & `macOS 12+`)**: Built on Tauri v2 + `libmpv` with dedicated **Direct3D 11 (`rgb10_a2` 10-bit)** swapchains on Windows and **64-bit Float Apple EDR / `CAMetalLayer` MoltenVK (`vo=gpu-next`) + VideoToolbox** hardware decoding on macOS.
- **Apple Mobile & Living Room (`iOS 17+` · `iPadOS 17+` · `Apple TV tvOS 17+`)**: Pure SwiftUI client featuring a **Dual Playback Engine (`AVPlayer` + `MPVKit` `libmpv` Metal / VideoToolbox)** — ultra-low-power `AVPlayer` + native PiP for MP4/HLS, and automatic or manual `libmpv` Metal hardware decoding for 100% DirectPlay of `.mkv` Blu-ray Remuxes, ASS/SSA styled subtitles, and PGS graphical subtitles, plus **tvOS Auto Frame Rate & HDR/DoVi Display Criteria Matching (AFR)**.
- **Android Mobile & Living Room (`Android 8.0+` Phone / Tablet & `Android TV / Google TV`)**: Universal single-APK Jetpack Compose + AndroidX Media3 (`ExoPlayer`) client with hardware HDR10 / Dolby Vision rendering, touch gestures (brightness, volume, horizontal Trickplay seek, hold-to-2.5x speed), native Picture-in-Picture (PiP), and **Android TV `Surface.setFrameRate` Auto Frame Rate Matching**.

---

## Key Highlights

- **100% DirectPlay for Emby & Jellyfin + `302` Cloud Redirect Proxy**: Zero-copy local `127.0.0.1` HTTP Byte-Range relay automatically strips origin `X-Emby-Token` headers across cross-domain `302` cloud drive redirects and bridges `socks5://` / HTTP system proxies seamlessly.
- **Standalone NAS & Cloud Storage Scraper (No Media Server Required)**:
  - **Native OpenList / Alist API v3 Driver**: Millisecond JSON directory traversal and direct `302` CDN link + custom header negotiation.
  - **Cross-Platform Pure-Rust SMBv2/v3 Driver**: Pipelined `#![forbid(unsafe_code)]` SMB2/3 client streaming random-access HTTP `206` Byte-Ranges directly to iOS, tvOS, Android, macOS, and Windows without OS volume mounting.
  - **WebDAV & Local Folders + Built-in TMDB / Kodi `.nfo` Scraper**: Automatic `SxxExx` season grouping, poster/backdrop scraping, multi-version grouping, and interactive **TMDB Fix Match**.
- **Full Cinema Playback Parity Across All 6 Platforms**:
  - **Online Subtitles**: Built-in OpenSubtitles REST API v1 (64KB MovieHash + query), Assrt, and Emby/Jellyfin remote subtitle search & live mounting + subtitle timing offset.
  - **Trickplay Timeline Previews**: Roku `.bif` binary archives and Jellyfin `10.9+` Tile Grid sprite sheets across Desktop, Mobile, and TV.
  - **Binge-Watching Loop**: In-player episode drawer, auto-play next episode countdown with stream pre-warming, Jellyfin `10.10+` Media Segments API, and per-series custom intro/outro skip rules.
  - **High-FPS DanmakuOverlay**: DandanPlay `16 MB` MD5 hash + metadata auto-matching rendered on 60/120Hz native Canvas across Desktop, iOS/tvOS, and Android/TV.
- **Multi-Dimensional Library Filtering & `A–Z` Quick Index**: Filter instant-paged libraries by **Genre, Year/Decade, Resolution (`4K / 1080p / 720p`), Dynamic Range (`Dolby Vision / HDR10 / SDR`), Watched state**, and jump immediately via the **`# / A–Z` index bar**.
- **Silent E2EE Cloud Sync & Trakt.tv / Bangumi Scrobbling**:
  - **PBKDF2-HMAC-SHA256 + ChaCha20-Poly1305** end-to-end encrypted sync across WebDAV, Private GitHub Gist, or S3/R2 — with startup auto-pull and debounced silent auto-push on playback stop.
  - Automatic two-way progress check-in to **Trakt.tv** and **Bangumi** upon `>= 85%` watch completion.
- **PIN-Locked Family & Parent Content Filter**: Hide designated Emby/Jellyfin libraries, IPTV groups, external sources, adult ratings, or custom genres across every surface, secured by a hardware-keychain-encrypted 4–8 digit PIN.

---

## Downloads & Package Managers

Grab prebuilt binaries from [**GitHub Releases**](https://github.com/zodiacdevelop/lumina-emby-player/releases):

- **macOS (`arm64` & `x64`)**: `Lumina-macOS-arm64.dmg` / `Lumina-macOS-x64.dmg` (or via Homebrew Cask manifest in [`packaging/homebrew/lumina.rb`](packaging/homebrew/lumina.rb))
- **Windows (`x64`)**: `Lumina_*_x64-setup.exe` / `Lumina-Windows-x64-Portable.zip` (or via Winget manifest in [`packaging/winget/`](packaging/winget/))
- **iOS / iPadOS & Apple TV (`arm64` Sideload IPA)**: `Lumina-iOS-arm64-unsigned.ipa` & `LuminaTV-tvOS-arm64-unsigned.ipa` (ready for AltStore, SideStore, TrollStore, Sideloadly, or Xcode signing) + Simulator bundles & 4-slice `LuminaCoreFFI.xcframework`
- **Android & Android TV (`arm64-v8a` & `x86_64`)**: `Lumina-Android-Mobile-TV-Universal.apk`

---

## License

Licensed under the [Apache License, Version 2.0](LICENSE).
