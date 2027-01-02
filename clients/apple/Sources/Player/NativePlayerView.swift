import AVFoundation
import AVKit
import MediaPlayer
import SwiftUI
import UIKit

@MainActor
final class ApplePlayerController: ObservableObject {
    let player = AVPlayer()
    let mpvBox = MpvControllerWeakBox()

    @Published var activeEngine: ApplePlaybackEngineKind = .avplayer
    @Published var currentTimeSec: Double = 0
    @Published var durationSec: Double = 0
    @Published var isPaused: Bool = false
    @Published var playbackSpeed: Double = 1.0
    @Published var subtitleDelaySec: Double = 0.0
    @Published var volumePct: Double = 100.0

    @Published var danmakuEnabled = true
    @Published var danmakuComments: [FfiDanmakuItem] = []
    @Published var trickplayManifest: FfiTrickplayManifest?

    @Published var activeLiveSourceIndex: Int = 0
    @Published var liveStreamUrls: [String] = []
    @Published var statusNotice: String?

    @Published var autoNextCancelled = false
    @Published var didTriggerAutoNext = false
    private var prefetchedNextEpisodeId: String?

    private final class ObserverBag: @unchecked Sendable {
        var timeObserverToken: Any?
        var itemStatusObservation: NSKeyValueObservation?
        var endObserver: NSObjectProtocol?
    }

    private let observers = ObserverBag()
    private var lastReportedSec: Double = -999
    private var activeTicketId: UUID?
    private var didTeardown = false
    private var ticket: ActivePlaybackTicket?
    private var runtimeRef: LuminaCoreRuntime?

    deinit {
        if let tok = observers.timeObserverToken {
            player.removeTimeObserver(tok)
        }
        if let endObs = observers.endObserver {
            NotificationCenter.default.removeObserver(endObs)
        }
        observers.itemStatusObservation?.invalidate()
    }

    func start(ticket: ActivePlaybackTicket, runtime: LuminaCoreRuntime?, autoFrameRate: Bool) {
        if activeTicketId == ticket.id {
            return
        }
        if activeTicketId != nil {
            teardownCurrentEngineOnly(reportFinalStop: true)
        }
        activeTicketId = ticket.id
        didTeardown = false
        autoNextCancelled = false
        didTriggerAutoNext = false
        prefetchedNextEpisodeId = nil
        self.ticket = ticket
        self.runtimeRef = runtime
        self.currentTimeSec = ticket.startPositionSec
        self.durationSec = ticket.durationSec
        self.activeEngine = (ticket.prefersMpvEngine && ApplePlaybackEngineKind.isMpvCompiledIn)
            ? .mpv
            : .avplayer

        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
        try? AVAudioSession.sharedInstance().setActive(true)

        if case .liveTv(_, _, let primary, let backups) = ticket.sourceKind {
            liveStreamUrls = [primary] + backups
        } else {
            liveStreamUrls = [ticket.playbackUrl.absoluteString]
        }

        if activeEngine == .avplayer {
            loadCurrentAvPlayerStream(
                url: ticket.playbackUrl,
                startSec: ticket.startPositionSec,
                autoFrameRate: autoFrameRate
            )
            installAvPlayerTimeObserver()
        } else {
            TvDisplayCriteriaCoordinator.applyIfSupported(
                enabled: autoFrameRate,
                fps: ticket.videoFps,
                dynamicRange: ticket.videoDynamicRange,
                avAsset: nil
            )
        }

        publishNowPlayingInfo(for: ticket)

        if let dmQuery = ticket.danmakuQuery, let rt = runtime {
            Task {
                if let matched = try? await rt.autoMatchDanmaku(query: dmQuery), matched.matched {
                    self.danmakuComments = matched.comments
                }
            }
        }

        if case .embyServer(let stream) = ticket.sourceKind, let rt = runtime {
            Task {
                let mf = await rt.resolveTrickplayManifest(
                    serverId: stream.serverId,
                    itemId: stream.itemId,
                    mediaSourceId: stream.mediaSourceId
                )
                if mf.kind != "none" {
                    self.trickplayManifest = mf
                }
            }
        } else {
            self.trickplayManifest = nil
        }
    }

    func toggleEngine(autoFrameRate: Bool) {
        guard ApplePlaybackEngineKind.isMpvCompiledIn, let ticket else { return }
        let savedSec = max(currentTimeSec, 0)
        let targetEngine: ApplePlaybackEngineKind = (activeEngine == .avplayer) ? .mpv : .avplayer

        if activeEngine == .avplayer {
            removeAvPlayerObservers()
            player.pause()
            player.replaceCurrentItem(with: nil)
            activeEngine = .mpv
            TvDisplayCriteriaCoordinator.applyIfSupported(
                enabled: autoFrameRate,
                fps: ticket.videoFps,
                dynamicRange: ticket.videoDynamicRange,
                avAsset: nil
            )
        } else {
            mpvBox.vc?.shutdown()
            activeEngine = .avplayer
            loadCurrentAvPlayerStream(
                url: ticket.playbackUrl,
                startSec: savedSec,
                autoFrameRate: autoFrameRate
            )
            installAvPlayerTimeObserver()
        }
        showTransientNotice("已无缝切换至 \(targetEngine.badgeTitle) 播放引擎")
    }

    func togglePlayPause() {
        if activeEngine == .mpv {
            mpvBox.vc?.togglePause()
        } else {
            if player.timeControlStatus == .playing {
                player.pause()
                isPaused = true
            } else {
                player.play()
                isPaused = false
            }
        }
    }

    func seek(to targetSec: Double) {
        let clamped = durationSec > 0 ? min(max(0, targetSec), durationSec) : max(0, targetSec)
        currentTimeSec = clamped
        if activeEngine == .mpv {
            mpvBox.vc?.seek(to: clamped)
        } else {
            let cm = CMTime(seconds: clamped, preferredTimescale: 600)
            player.seek(to: cm, toleranceBefore: .zero, toleranceAfter: .zero)
        }
    }

    func setPlaybackSpeed(_ speed: Double) {
        playbackSpeed = speed
        if activeEngine == .mpv {
            mpvBox.vc?.setSpeed(speed)
        } else {
            player.rate = Float(speed)
        }
    }

    func adjustVolume(deltaPct: Double) {
        let next = min(max(0, volumePct + deltaPct), 100)
        volumePct = next
        if activeEngine == .mpv {
            mpvBox.vc?.setVolume(next)
        } else {
            player.volume = Float(next / 100.0)
        }
    }

    func adjustSubtitleDelay(by deltaSec: Double) {
        let next = ((subtitleDelaySec + deltaSec) * 10).rounded() / 10
        subtitleDelaySec = next
        if activeEngine == .mpv {
            mpvBox.vc?.setSubtitleDelay(next)
            showTransientNotice(String(format: "字幕时间轴偏移：%+.1f 秒", next))
        } else {
            showTransientNotice("字幕时间轴偏移需在 MPV Metal 引擎下生效")
        }
    }

    func mountExternalSubtitle(localPath: String, autoFrameRate: Bool) {
        if activeEngine == .avplayer && ApplePlaybackEngineKind.isMpvCompiledIn {
            toggleEngine(autoFrameRate: autoFrameRate)
            Task { @MainActor in
                try? await Task.sleep(nanoseconds: 350_000_000)
                self.mpvBox.vc?.addExternalSubtitle(filePath: localPath)
                self.showTransientNotice("已切换至 MPV Metal 并挂载外挂字幕")
            }
        } else {
            mpvBox.vc?.addExternalSubtitle(filePath: localPath)
            showTransientNotice("已成功挂载在线字幕")
        }
    }

    func cycleAudioTrack() {
        guard activeEngine == .mpv, let vc = mpvBox.vc else {
            showTransientNotice("请在 AVPlayer 原生菜单或切换至 MPV Metal 切音轨")
            return
        }
        showTransientNotice("音轨：\(vc.cycleAudioTrack())")
    }

    func cycleSubtitleTrack() {
        guard activeEngine == .mpv, let vc = mpvBox.vc else {
            showTransientNotice("请在 AVPlayer 原生菜单或切换至 MPV Metal 切字幕")
            return
        }
        showTransientNotice("字幕：\(vc.cycleSubtitleTrack())")
    }

    func switchLiveSource(to index: Int) {
        guard index >= 0 && index < liveStreamUrls.count,
              let nextURL = URL(string: liveStreamUrls[index])
        else { return }
        activeLiveSourceIndex = index
        showTransientNotice("已切换至直播线路 #\(index + 1)")
        if activeEngine == .mpv {
            mpvBox.vc?.loadStream(url: nextURL, startSec: 0, headers: ticket?.httpHeaders ?? [:])
        } else {
            loadCurrentAvPlayerStream(url: nextURL, startSec: 0, autoFrameRate: false)
        }
    }

    func handleMpvTimeTick(posSec: Double, durSec: Double, paused: Bool) {
        if posSec.isFinite && posSec >= 0 {
            currentTimeSec = posSec
        }
        if durSec.isFinite && durSec > 1 {
            durationSec = durSec
        }
        isPaused = paused
        maybePrefetchNextEpisode()
        if abs(currentTimeSec - lastReportedSec) >= 10.0 {
            lastReportedSec = currentTimeSec
            reportProgress(positionSec: currentTimeSec, paused: paused, stopped: false)
        }
    }

    func handleStreamFailed() {
        let nextIdx = activeLiveSourceIndex + 1
        if liveStreamUrls.count > 1 && nextIdx < liveStreamUrls.count {
            switchLiveSource(to: nextIdx)
            showTransientNotice("当前直播源不可用，已自动切换至备用源 #\(nextIdx + 1)")
        } else if activeEngine == .avplayer && ApplePlaybackEngineKind.isMpvCompiledIn {
            toggleEngine(autoFrameRate: true)
        }
    }

    private func installAvPlayerTimeObserver() {
        removeAvPlayerObservers()
        let interval = CMTime(seconds: 1.0, preferredTimescale: 600)
        observers.timeObserverToken = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { [weak self] time in
            Task { @MainActor [weak self] in
                self?.handleAvTimeTick(time)
            }
        }
    }

    private func removeAvPlayerObservers() {
        if let tok = observers.timeObserverToken {
            player.removeTimeObserver(tok)
            observers.timeObserverToken = nil
        }
        if let endObs = observers.endObserver {
            NotificationCenter.default.removeObserver(endObs)
            observers.endObserver = nil
        }
        observers.itemStatusObservation?.invalidate()
        observers.itemStatusObservation = nil
    }

    private func loadCurrentAvPlayerStream(url: URL, startSec: Double, autoFrameRate: Bool) {
        observers.itemStatusObservation?.invalidate()
        if let endObs = observers.endObserver {
            NotificationCenter.default.removeObserver(endObs)
            observers.endObserver = nil
        }

        let asset: AVURLAsset
        if !url.isFileURL, let headers = ticket?.httpHeaders, !headers.isEmpty {
            asset = AVURLAsset(url: url, options: ["AVURLAssetHTTPHeaderFieldsKey": headers])
        } else {
            asset = AVURLAsset(url: url)
        }
        let item = AVPlayerItem(asset: asset)
        if let ticket {
            item.externalMetadata = buildExternalMetadata(for: ticket)
            TvDisplayCriteriaCoordinator.applyIfSupported(
                enabled: autoFrameRate,
                fps: ticket.videoFps,
                dynamicRange: ticket.videoDynamicRange,
                avAsset: asset
            )
        }

        observers.itemStatusObservation = item.observe(\.status, options: [.new]) { [weak self] observedItem, _ in
            Task { @MainActor [weak self] in
                guard let self else { return }
                if observedItem.status == .failed {
                    self.handleStreamFailed()
                }
            }
        }

        observers.endObserver = NotificationCenter.default.addObserver(
            forName: .AVPlayerItemDidPlayToEndTime,
            object: item,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.didTriggerAutoNext = true
            }
        }

        player.replaceCurrentItem(with: item)
        if startSec > 1.5 {
            let start = CMTime(seconds: startSec, preferredTimescale: 600)
            player.seek(to: start, toleranceBefore: .zero, toleranceAfter: .zero)
            currentTimeSec = startSec
        }
        player.play()
    }

    private func handleAvTimeTick(_ time: CMTime) {
        let sec = CMTimeGetSeconds(time)
        guard sec.isFinite && sec >= 0 else { return }
        currentTimeSec = sec
        if let itemDur = player.currentItem?.duration {
            let d = CMTimeGetSeconds(itemDur)
            if d.isFinite && d > 1 {
                durationSec = d
            }
        }
        isPaused = player.timeControlStatus != .playing
        maybePrefetchNextEpisode()
        if abs(sec - lastReportedSec) >= 10.0 {
            lastReportedSec = sec
            reportProgress(positionSec: sec, paused: isPaused, stopped: false)
        }
    }

    private func maybePrefetchNextEpisode() {
        guard let ticket,
              durationSec > 60,
              currentTimeSec >= durationSec - 45,
              let nextEp = nextEpisodeInQueue(for: ticket),
              prefetchedNextEpisodeId != nextEp.id,
              let rt = runtimeRef
        else { return }

        prefetchedNextEpisodeId = nextEp.id
        if case .embyServer(let stream) = ticket.sourceKind {
            let sid = stream.serverId
            let nid = nextEp.id
            Task.detached {
                _ = try? await rt.resolvePlaybackStream(
                    serverId: sid,
                    itemId: nid,
                    mediaSourceId: nil,
                    resumePosition: false
                )
            }
        }
    }

    func nextEpisodeInQueue(for ticket: ActivePlaybackTicket) -> PlaybackQueueEpisode? {
        guard let curId = ticket.currentEpisodeId,
              let idx = ticket.episodeQueue.firstIndex(where: { $0.id == curId }),
              idx + 1 < ticket.episodeQueue.count
        else { return nil }
        return ticket.episodeQueue[idx + 1]
    }

    func teardownAndReportStop() {
        guard !didTeardown else { return }
        didTeardown = true
        teardownCurrentEngineOnly(reportFinalStop: true)
        TvDisplayCriteriaCoordinator.resetToSystemDefault()
    }

    private func teardownCurrentEngineOnly(reportFinalStop: Bool) {
        let avSec = CMTimeGetSeconds(player.currentTime())
        let finalSec = (activeEngine == .avplayer && avSec.isFinite)
            ? max(currentTimeSec, avSec)
            : currentTimeSec

        removeAvPlayerObservers()
        player.pause()
        player.replaceCurrentItem(with: nil)
        mpvBox.vc?.shutdown()
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil

        if reportFinalStop && finalSec.isFinite && finalSec > 0.5 {
            reportProgress(positionSec: finalSec, paused: true, stopped: true)
        }
    }

    func showTransientNotice(_ text: String) {
        statusNotice = text
        Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 2_600_000_000)
            if self?.statusNotice == text {
                self?.statusNotice = nil
            }
        }
    }

    private func reportProgress(positionSec: Double, paused: Bool, stopped: Bool) {
        guard let rt = runtimeRef, let ticket else { return }
        let effDur = durationSec > 1 ? durationSec : max(ticket.durationSec, positionSec)
        switch ticket.sourceKind {
        case .embyServer(let stream):
            let report = FfiProgressReport(
                serverId: stream.serverId,
                itemId: stream.itemId,
                mediaSourceId: stream.mediaSourceId,
                playSessionId: stream.playSessionId,
                positionSec: positionSec,
                isPaused: paused,
                stopped: stopped
            )
            Task.detached {
                try? await rt.reportPlaybackProgress(report: report)
            }
        case .externalSource(let grp, let ext):
            if stopped {
                let gid = grp.id
                let eid = ext.episodeId
                Task.detached {
                    await rt.reportExternalPlaybackStopped(
                        groupId: gid,
                        episodeId: eid,
                        positionSec: positionSec,
                        durationSec: effDur
                    )
                }
            } else {
                rt.reportExternalWatchProgress(
                    groupId: grp.id,
                    episodeId: ext.episodeId,
                    positionSec: positionSec,
                    durationSec: effDur
                )
            }
        case .liveTv:
            break
        }
    }

    private func buildExternalMetadata(for ticket: ActivePlaybackTicket) -> [AVMetadataItem] {
        var items: [AVMetadataItem] = []
        let titleItem = AVMutableMetadataItem()
        titleItem.identifier = .commonIdentifierTitle
        titleItem.value = ticket.title as NSString
        titleItem.extendedLanguageTag = "und"
        items.append(titleItem)

        if let sub = ticket.subtitle {
            let subItem = AVMutableMetadataItem()
            subItem.identifier = .commonIdentifierArtist
            subItem.value = sub as NSString
            subItem.extendedLanguageTag = "und"
            items.append(subItem)
        }
        return items
    }

    private func publishNowPlayingInfo(for ticket: ActivePlaybackTicket) {
        var info: [String: Any] = [
            MPMediaItemPropertyTitle: ticket.title,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: ticket.startPositionSec,
            MPNowPlayingInfoPropertyPlaybackRate: 1.0,
        ]
        if let sub = ticket.subtitle {
            info[MPMediaItemPropertyArtist] = sub
        }
        if ticket.durationSec > 0 {
            info[MPMediaItemPropertyPlaybackDuration] = ticket.durationSec
        }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = info
    }
}

struct NativePlayerView: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    @Environment(\.dismiss) private var dismiss
    let ticket: ActivePlaybackTicket

    @StateObject private var controller = ApplePlayerController()

    @State private var showEpisodeDrawer = false
    @State private var showOnlineSubtitles = false
    @State private var showSkipRuleEditor = false

    // Touch gesture states (iOS / iPadOS)
    @State private var isHoldingSpeed = false
    @State private var scrubPreviewSec: Double?
    @State private var gestureHudLabel: String?
    @State private var dragAxisLocked: Int = 0 // 0 = undecided, 1 = horizontal seek, 2 = vertical bright/vol
    @State private var dragBaseSec: Double = 0
    @State private var dragBaseBrightness: CGFloat = 0.5
    @State private var dragBaseVolume: Double = 100

    private var nextEpisode: PlaybackQueueEpisode? {
        controller.nextEpisodeInQueue(for: ticket)
    }

    private var showSkipIntro: Bool {
        guard let start = ticket.introStartSec, let end = ticket.introEndSec, end > start else {
            return false
        }
        return controller.currentTimeSec >= start && controller.currentTimeSec < end - 1.0
    }

    private var showNextEpisodePrompt: Bool {
        guard !controller.autoNextCancelled, nextEpisode != nil else { return false }
        let dur = max(controller.durationSec, ticket.durationSec)
        if let credits = ticket.creditsStartSec, credits > 30, controller.currentTimeSec >= credits {
            return true
        }
        return dur > 90 && controller.currentTimeSec >= dur - 15
    }

    var body: some View {
        GeometryReader { geo in
            ZStack {
                Color.black.ignoresSafeArea()

                if controller.activeEngine == .mpv {
                    MpvMetalContainerView(
                        url: ticket.playbackUrl,
                        startPositionSec: max(controller.currentTimeSec, ticket.startPositionSec),
                        httpHeaders: ticket.httpHeaders,
                        coordinatorBox: controller.mpvBox,
                        onTimeUpdate: { pos, dur, paused in
                            controller.handleMpvTimeTick(posSec: pos, durSec: dur, paused: paused)
                        },
                        onEndOfFile: {
                            controller.didTriggerAutoNext = true
                        },
                        onStreamFailed: {
                            controller.handleStreamFailed()
                        }
                    )
                    .ignoresSafeArea()
                } else {
                    AVPlayerContainerView(
                        controller: controller,
                        hasEpisodes: ticket.episodeQueue.count > 1,
                        onOpenEpisodes: { showEpisodeDrawer = true },
                        onOpenSubtitles: { showOnlineSubtitles = true },
                        onSwitchEngine: {
                            controller.toggleEngine(autoFrameRate: vm.playerPrefs.autoFrameRateMatch)
                        }
                    )
                    .ignoresSafeArea()
                }

                if controller.danmakuEnabled && !controller.danmakuComments.isEmpty {
                    DanmakuCanvasOverlay(
                        currentTimeSec: controller.currentTimeSec,
                        comments: controller.danmakuComments
                    )
                    .ignoresSafeArea()
                    .allowsHitTesting(false)
                }

                #if !os(tvOS)
                // Touch Gesture Surface (Horizontal Trickplay Seek, Left Brightness, Right Volume, Long-Press 2.5x)
                // Placed cleanly across the central 64% viewport so top & bottom transport bars remain clickable.
                Color.clear
                    .contentShape(Rectangle())
                    .padding(.top, 78)
                    .padding(.bottom, 96)
                    .onTapGesture(count: 2) {
                        controller.togglePlayPause()
                    }
                    .gesture(
                        DragGesture(minimumDistance: 16)
                            .onChanged { value in
                                handleTouchDragChanged(value, viewportSize: geo.size)
                            }
                            .onEnded { _ in
                                if let target = scrubPreviewSec {
                                    controller.seek(to: target)
                                }
                                scrubPreviewSec = nil
                                gestureHudLabel = nil
                                dragAxisLocked = 0
                            }
                    )
                    .simultaneousGesture(
                        LongPressGesture(minimumDuration: 0.45)
                            .onEnded { _ in
                                isHoldingSpeed = true
                                controller.setPlaybackSpeed(vm.playerPrefs.holdSpeedMultiplier)
                            }
                    )
                    .simultaneousGesture(
                        DragGesture(minimumDistance: 0)
                            .onEnded { _ in
                                if isHoldingSpeed {
                                    isHoldingSpeed = false
                                    controller.setPlaybackSpeed(1.0)
                                }
                            }
                    )
                #endif

                // Center Gesture / Trickplay Scrubbing Preview Card
                if let previewSec = scrubPreviewSec {
                    TrickplayScrubPreviewOverlay(
                        runtime: vm.runtime,
                        manifest: controller.trickplayManifest,
                        previewSec: previewSec,
                        durationSec: max(controller.durationSec, ticket.durationSec)
                    )
                } else if isHoldingSpeed {
                    Text(String(format: "⚡️ %.1fx 倍速快进中", vm.playerPrefs.holdSpeedMultiplier))
                        .font(.callout.bold())
                        .padding(.horizontal, 18)
                        .padding(.vertical, 10)
                        .background(.ultraThinMaterial, in: Capsule())
                        .foregroundStyle(.white)
                } else if let hud = gestureHudLabel {
                    Text(hud)
                        .font(.callout.bold())
                        .padding(.horizontal, 18)
                        .padding(.vertical, 10)
                        .background(.ultraThinMaterial, in: Capsule())
                        .foregroundStyle(.white)
                }

                // Top & Bottom Overlay Controls
                VStack {
                    #if !os(tvOS)
                    topMobileBar
                    #endif

                    if let notice = controller.statusNotice {
                        Text(notice)
                            .font(.caption.bold())
                            .padding(.horizontal, 16)
                            .padding(.vertical, 8)
                            .background(.ultraThinMaterial, in: Capsule())
                            .foregroundStyle(.white)
                            .padding(.top, 10)
                    }

                    Spacer()

                    HStack(alignment: .bottom) {
                        Spacer()
                        VStack(alignment: .trailing, spacing: 10) {
                            if showSkipIntro, let introEnd = ticket.introEndSec {
                                Button {
                                    controller.seek(to: introEnd)
                                } label: {
                                    Label("跳过片头", systemImage: "forward.end.fill")
                                        .font(.callout.bold())
                                        .padding(.horizontal, 20)
                                        .padding(.vertical, 12)
                                        .background(LuminaPalette.accent, in: Capsule())
                                        .foregroundStyle(.white)
                                }
                                .buttonStyle(.plain)
                            }

                            if showNextEpisodePrompt, let nextEp = nextEpisode {
                                HStack(spacing: 10) {
                                    Button {
                                        playQueueEpisode(nextEp)
                                    } label: {
                                        Label(
                                            String(format: "下一集 S%02dE%02d", nextEp.seasonNumber, nextEp.episodeNumber),
                                            systemImage: "play.fill"
                                        )
                                        .font(.callout.bold())
                                        .padding(.horizontal, 18)
                                        .padding(.vertical, 11)
                                        .background(LuminaPalette.accent, in: Capsule())
                                        .foregroundStyle(.white)
                                    }
                                    .buttonStyle(.plain)

                                    Button {
                                        controller.autoNextCancelled = true
                                    } label: {
                                        Image(systemName: "xmark")
                                            .font(.caption.bold())
                                            .padding(11)
                                            .background(.ultraThinMaterial, in: Circle())
                                            .foregroundStyle(.white)
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }
                    }
                    .padding(.horizontal, 26)
                    .padding(.bottom, controller.activeEngine == .mpv ? 18 : 92)

                    if controller.activeEngine == .mpv {
                        mpvBottomTransportBar
                    }
                }
            }
        }
        .sheet(isPresented: $showEpisodeDrawer) {
            AppleEpisodeDrawerSheet(
                episodes: ticket.episodeQueue,
                currentEpisodeId: ticket.currentEpisodeId,
                onSelect: { ep in
                    showEpisodeDrawer = false
                    playQueueEpisode(ep)
                }
            )
        }
        .sheet(isPresented: $showOnlineSubtitles) {
            AppleOnlineSubtitleSheet(
                ticket: ticket,
                subtitleDelaySec: controller.subtitleDelaySec,
                onAdjustDelay: { delta in controller.adjustSubtitleDelay(by: delta) },
                onMountedSubtitle: { localPath in
                    showOnlineSubtitles = false
                    controller.mountExternalSubtitle(
                        localPath: localPath,
                        autoFrameRate: vm.playerPrefs.autoFrameRateMatch
                    )
                }
            )
        }
        .sheet(isPresented: $showSkipRuleEditor) {
            if let seriesKey = ticket.seriesKey {
                AppleSeriesSkipRuleSheet(seriesKey: seriesKey)
            }
        }
        .onAppear {
            controller.start(
                ticket: ticket,
                runtime: vm.runtime,
                autoFrameRate: vm.playerPrefs.autoFrameRateMatch
            )
            if vm.playerPrefs.skipIntroMode == "auto",
               let introEnd = ticket.introEndSec,
               ticket.startPositionSec < introEnd - 2
            {
                controller.seek(to: introEnd)
            }
        }
        .onChange(of: ticket.id) { _, _ in
            controller.start(
                ticket: ticket,
                runtime: vm.runtime,
                autoFrameRate: vm.playerPrefs.autoFrameRateMatch
            )
        }
        .onChange(of: controller.didTriggerAutoNext) { _, triggered in
            if triggered && !controller.autoNextCancelled, let nextEp = nextEpisode {
                playQueueEpisode(nextEp)
            }
        }
        .onDisappear {
            controller.teardownAndReportStop()
        }
    }

    #if !os(tvOS)
    private var topMobileBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 10) {
                Button {
                    dismiss()
                } label: {
                    Label("返回", systemImage: "chevron.backward")
                        .font(.subheadline.bold())
                        .padding(.horizontal, 14)
                        .padding(.vertical, 8)
                        .background(.ultraThinMaterial, in: Capsule())
                        .foregroundStyle(.white)
                }
                .buttonStyle(.plain)

                if ApplePlaybackEngineKind.isMpvCompiledIn {
                    Button {
                        controller.toggleEngine(autoFrameRate: vm.playerPrefs.autoFrameRateMatch)
                    } label: {
                        Label(
                            controller.activeEngine.badgeTitle,
                            systemImage: "cpu.fill"
                        )
                        .font(.caption.bold())
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .background(.ultraThinMaterial, in: Capsule())
                        .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)
                }

                if ticket.episodeQueue.count > 1 {
                    Button {
                        showEpisodeDrawer = true
                    } label: {
                        Label("选集 (\(ticket.episodeQueue.count))", systemImage: "list.number")
                            .font(.caption.bold())
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .background(.ultraThinMaterial, in: Capsule())
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)
                }

                Button {
                    showOnlineSubtitles = true
                } label: {
                    Label("在线字幕", systemImage: "captions.bubble")
                        .font(.caption.bold())
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .background(.ultraThinMaterial, in: Capsule())
                        .foregroundStyle(.white)
                }
                .buttonStyle(.plain)

                if controller.activeEngine == .mpv {
                    Button {
                        controller.cycleAudioTrack()
                    } label: {
                        Label("音轨", systemImage: "waveform")
                            .font(.caption.bold())
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .background(.ultraThinMaterial, in: Capsule())
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)

                    Button {
                        controller.cycleSubtitleTrack()
                    } label: {
                        Label("内封字幕", systemImage: "text.bubble")
                            .font(.caption.bold())
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .background(.ultraThinMaterial, in: Capsule())
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)
                }

                if ticket.seriesKey != nil {
                    Button {
                        showSkipRuleEditor = true
                    } label: {
                        Label("片头片尾", systemImage: "scissors")
                            .font(.caption.bold())
                            .padding(.horizontal, 12)
                            .padding(.vertical, 8)
                            .background(.ultraThinMaterial, in: Capsule())
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)
                }

                if controller.liveStreamUrls.count > 1 {
                    Button {
                        let next = (controller.activeLiveSourceIndex + 1) % controller.liveStreamUrls.count
                        controller.switchLiveSource(to: next)
                    } label: {
                        Label(
                            "线路 \(controller.activeLiveSourceIndex + 1)/\(controller.liveStreamUrls.count)",
                            systemImage: "antenna.radiowaves.left.and.right"
                        )
                        .font(.caption.bold())
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .background(.ultraThinMaterial, in: Capsule())
                        .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)
                }

                if !controller.danmakuComments.isEmpty {
                    Button {
                        controller.danmakuEnabled.toggle()
                    } label: {
                        Label(
                            controller.danmakuEnabled
                                ? "弹幕 (\(controller.danmakuComments.count))"
                                : "弹幕关",
                            systemImage: controller.danmakuEnabled
                                ? "captions.bubble.fill"
                                : "captions.bubble"
                        )
                        .font(.caption.bold())
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .background(.ultraThinMaterial, in: Capsule())
                        .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 14)
        }
    }

    private func handleTouchDragChanged(_ value: DragGesture.Value, viewportSize: CGSize) {
        let dx = value.translation.width
        let dy = value.translation.height
        if dragAxisLocked == 0 {
            if abs(dx) > abs(dy) * 1.25 {
                dragAxisLocked = 1
                dragBaseSec = controller.currentTimeSec
            } else {
                dragAxisLocked = 2
                dragBaseBrightness = UIScreen.main.brightness
                dragBaseVolume = controller.volumePct
            }
        }

        if dragAxisLocked == 1 {
            let dur = max(controller.durationSec, ticket.durationSec)
            let spanSec = min(max(dur * 0.25, 90.0), 360.0)
            let deltaSec = Double(dx / max(viewportSize.width, 320)) * spanSec
            let target = dur > 0
                ? min(max(0, dragBaseSec + deltaSec), dur)
                : max(0, dragBaseSec + deltaSec)
            scrubPreviewSec = target
        } else if dragAxisLocked == 2 {
            let normDelta = -dy / max(viewportSize.height * 0.65, 220)
            if value.startLocation.x < viewportSize.width * 0.5 {
                let nextB = min(max(0.02, dragBaseBrightness + normDelta), 1.0)
                UIScreen.main.brightness = nextB
                gestureHudLabel = "☀️ 屏幕亮度 \(Int(round(nextB * 100)))%"
            } else {
                let nextV = min(max(0, dragBaseVolume + Double(normDelta) * 100.0), 100.0)
                controller.adjustVolume(deltaPct: nextV - controller.volumePct)
                gestureHudLabel = "🔊 音量 \(Int(round(nextV)))%"
            }
        }
    }
    #endif

    private var mpvBottomTransportBar: some View {
        let dur = max(controller.durationSec, ticket.durationSec, 1)
        return VStack(spacing: 8) {
            HStack(spacing: 14) {
                Button {
                    controller.togglePlayPause()
                } label: {
                    Image(systemName: controller.isPaused ? "play.fill" : "pause.fill")
                        .font(.headline)
                        .frame(width: 36, height: 36)
                        .background(Color.white.opacity(0.14), in: Circle())
                        .foregroundStyle(.white)
                }
                .buttonStyle(.plain)

                Text(formatTime(scrubPreviewSec ?? controller.currentTimeSec))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.white)

                #if os(tvOS)
                ProgressView(value: min(max(controller.currentTimeSec, 0), dur), total: dur)
                    .tint(LuminaPalette.accent)

                Button("-15s") { controller.seek(to: controller.currentTimeSec - 15) }
                    .font(.caption.bold())
                Button("+15s") { controller.seek(to: controller.currentTimeSec + 15) }
                    .font(.caption.bold())
                if ticket.episodeQueue.count > 1 {
                    Button("选集") { showEpisodeDrawer = true }
                        .font(.caption.bold())
                }
                Button("在线字幕") { showOnlineSubtitles = true }
                    .font(.caption.bold())
                Button("音轨") { controller.cycleAudioTrack() }
                    .font(.caption.bold())
                Button("字幕轨") { controller.cycleSubtitleTrack() }
                    .font(.caption.bold())
                Button("切 AVPlayer") {
                    controller.toggleEngine(autoFrameRate: vm.playerPrefs.autoFrameRateMatch)
                }
                .font(.caption.bold())
                #else
                Slider(
                    value: Binding(
                        get: { scrubPreviewSec ?? controller.currentTimeSec },
                        set: { scrubPreviewSec = $0 }
                    ),
                    in: 0...dur,
                    onEditingChanged: { editing in
                        if !editing, let target = scrubPreviewSec {
                            controller.seek(to: target)
                            scrubPreviewSec = nil
                        }
                    }
                )
                .tint(LuminaPalette.accent)
                #endif

                Text(formatTime(dur))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.white.opacity(0.75))
            }
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 12)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .padding(.horizontal, 20)
        .padding(.bottom, 18)
    }

    private func playQueueEpisode(_ ep: PlaybackQueueEpisode) {
        switch ticket.sourceKind {
        case .embyServer(let stream):
            let cards: [FfiMediaCard] = ticket.episodeQueue.map { q in
                FfiMediaCard(
                    id: q.id,
                    serverId: stream.serverId,
                    name: q.title,
                    itemType: "Episode",
                    year: nil,
                    rating: nil,
                    overview: nil,
                    seriesId: stream.seriesId,
                    seriesName: nil,
                    seasonNumber: q.seasonNumber,
                    episodeNumber: q.episodeNumber,
                    posterUrl: nil,
                    backdropUrl: nil,
                    durationSec: q.durationSec,
                    positionSec: 0,
                    progressPct: 0,
                    isFavorite: false,
                    isPlayed: false,
                    badges: []
                )
            }
            Task {
                await vm.launchEmbyPlayback(
                    serverId: stream.serverId,
                    itemId: ep.id,
                    resumePosition: false,
                    seasonNumber: ep.seasonNumber,
                    episodeNumber: ep.episodeNumber,
                    preloadedEpisodes: cards
                )
            }
        case .externalSource(let group, _):
            Task {
                await vm.launchExternalPlayback(
                    group: group,
                    episode: ep.externalEpisode,
                    resume: false
                )
            }
        case .liveTv:
            break
        }
    }

    private func formatTime(_ sec: Double) -> String {
        let total = max(Int(sec.isFinite ? sec : 0), 0)
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        return h > 0
            ? String(format: "%d:%02d:%02d", h, m, s)
            : String(format: "%02d:%02d", m, s)
    }
}

// MARK: - Trickplay Timeline Scrubbing Thumbnail Card (.bif & Jellyfin Sprite Sheet Crop)

struct TrickplayScrubPreviewOverlay: View {
    let runtime: LuminaCoreRuntime?
    let manifest: FfiTrickplayManifest?
    let previewSec: Double
    let durationSec: Double

    var body: some View {
        VStack(spacing: 8) {
            if let rt = runtime,
               let mf = manifest,
               let loc = rt.trickplayFrameLocation(manifest: mf, timeSec: previewSec),
               let imgUrl = URL(string: loc.imageUrl)
            {
                if loc.isSpriteSheet && loc.cropWidth > 0 && loc.cropHeight > 0 {
                    let displayW: CGFloat = 192
                    let displayH: CGFloat = displayW * CGFloat(loc.cropHeight) / CGFloat(max(loc.cropWidth, 1))
                    let scaleX = displayW / CGFloat(loc.cropWidth)
                    let scaleY = displayH / CGFloat(loc.cropHeight)
                    let sheetW = displayW * CGFloat(max(loc.sheetColumns, 1))
                    let sheetH = displayH * CGFloat(max(loc.sheetRows, 1))

                    AsyncImage(url: imgUrl) { phase in
                        if let image = phase.image {
                            image
                                .resizable()
                                .frame(width: sheetW, height: sheetH)
                                .offset(
                                    x: -CGFloat(loc.cropX) * scaleX,
                                    y: -CGFloat(loc.cropY) * scaleY
                                )
                        } else {
                            Color.black.opacity(0.6)
                        }
                    }
                    .frame(width: displayW, height: displayH, alignment: .topLeading)
                    .clipped()
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .strokeBorder(Color.white.opacity(0.25), lineWidth: 1)
                    )
                } else {
                    AsyncImage(url: imgUrl) { phase in
                        if let image = phase.image {
                            image
                                .resizable()
                                .aspectRatio(contentMode: .fill)
                        } else {
                            Color.black.opacity(0.6)
                        }
                    }
                    .frame(width: 192, height: 108)
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .strokeBorder(Color.white.opacity(0.25), lineWidth: 1)
                    )
                }
            }

            Text(
                durationSec > 0
                    ? "\(formatClock(previewSec)) / \(formatClock(durationSec))"
                    : formatClock(previewSec)
            )
            .font(.callout.monospacedDigit().bold())
            .padding(.horizontal, 14)
            .padding(.vertical, 6)
            .background(.ultraThinMaterial, in: Capsule())
            .foregroundStyle(.white)
        }
    }

    private func formatClock(_ sec: Double) -> String {
        let total = max(Int(sec.isFinite ? sec : 0), 0)
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%02d:%02d", m, s)
    }
}

// MARK: - In-Player Episode Drawer, Online Subtitle Search & Skip Rule Sheets

struct AppleEpisodeDrawerSheet: View {
    @Environment(\.dismiss) private var dismiss
    let episodes: [PlaybackQueueEpisode]
    let currentEpisodeId: String?
    let onSelect: (PlaybackQueueEpisode) -> Void

    var body: some View {
        NavigationStack {
            List(episodes) { ep in
                let isCurrent = ep.id == currentEpisodeId
                Button {
                    onSelect(ep)
                } label: {
                    HStack {
                        Text(String(format: "S%02dE%02d", ep.seasonNumber, ep.episodeNumber))
                            .font(.subheadline.monospacedDigit().bold())
                            .foregroundStyle(isCurrent ? LuminaPalette.accent : .secondary)
                        Text(ep.title)
                            .font(.body.weight(isCurrent ? .bold : .regular))
                            .foregroundStyle(.primary)
                        Spacer()
                        if isCurrent {
                            Image(systemName: "waveform")
                                .foregroundStyle(LuminaPalette.accent)
                        }
                    }
                }
            }
            .navigationTitle("选集播放 (\(episodes.count))")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("关闭") { dismiss() }
                }
            }
        }
    }
}

struct AppleOnlineSubtitleSheet: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    @Environment(\.dismiss) private var dismiss
    let ticket: ActivePlaybackTicket
    let subtitleDelaySec: Double
    let onAdjustDelay: (Double) -> Void
    let onMountedSubtitle: (String) -> Void

    @State private var queryTitle: String = ""
    @State private var candidates: [FfiSubtitleCandidate] = []
    @State private var isSearching = false
    @State private var downloadingId: String?

    var body: some View {
        NavigationStack {
            VStack(spacing: 14) {
                HStack(spacing: 12) {
                    Text(String(format: "字幕时间偏移：%+.1fs", subtitleDelaySec))
                        .font(.subheadline.monospacedDigit())
                    Spacer()
                    Button("-0.5s") { onAdjustDelay(-0.5) }
                        .buttonStyle(.bordered)
                    Button("+0.5s") { onAdjustDelay(0.5) }
                        .buttonStyle(.bordered)
                }
                .padding(.horizontal, 18)
                .padding(.top, 12)

                HStack(spacing: 10) {
                    TextField("搜索片名（OpenSubtitles / Assrt / 服务端）", text: $queryTitle)
                        .padding(10)
                        .background(Color.secondary.opacity(0.15), in: RoundedRectangle(cornerRadius: 10))
                    Button("搜索") {
                        Task { await runSearch() }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(isSearching)
                }
                .padding(.horizontal, 18)

                if isSearching {
                    ProgressView("正在检索在线字幕库…")
                        .padding(.top, 30)
                    Spacer()
                } else if candidates.isEmpty {
                    Text("未找到候选字幕（可在设置页填写 OpenSubtitles API Key 或射手网 Assrt Token）")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                        .padding(24)
                    Spacer()
                } else {
                    List(candidates, id: \.id) { cand in
                        Button {
                            Task { await downloadCandidate(cand) }
                        } label: {
                            HStack {
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(cand.name)
                                        .font(.subheadline.bold())
                                    Text("\(cand.source.uppercased()) · \(cand.language) · \(cand.format.uppercased())")
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }
                                Spacer()
                                if downloadingId == cand.id {
                                    ProgressView()
                                } else {
                                    Image(systemName: "arrow.down.circle")
                                }
                            }
                        }
                        .disabled(downloadingId != nil)
                    }
                }
            }
            .navigationTitle("在线字幕搜索与偏移")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("关闭") { dismiss() }
                }
            }
            .onAppear {
                queryTitle = ticket.title
                Task { await runSearch() }
            }
        }
    }

    private func runSearch() async {
        guard let rt = vm.runtime else { return }
        let kw = queryTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !kw.isEmpty else { return }
        isSearching = true
        defer { isSearching = false }

        var srvId: String?
        var itemId = "external"
        var fileSize: UInt64?
        switch ticket.sourceKind {
        case .embyServer(let s):
            srvId = s.serverId
            itemId = s.itemId
            fileSize = s.fileSize
        case .externalSource(_, let ext):
            fileSize = ext.fileSize
        case .liveTv:
            break
        }

        if let list = try? await rt.searchOnlineSubtitles(
            serverId: srvId,
            itemId: itemId,
            title: kw,
            streamUrl: ticket.playbackUrl.isFileURL ? ticket.playbackUrl.path : nil,
            fileSize: fileSize
        ) {
            candidates = list
        }
    }

    private func downloadCandidate(_ cand: FfiSubtitleCandidate) async {
        guard let rt = vm.runtime else { return }
        downloadingId = cand.id
        defer { downloadingId = nil }

        var srvId: String?
        if case .embyServer(let s) = ticket.sourceKind {
            srvId = s.serverId
        }
        do {
            let sub = try await rt.downloadOnlineSubtitle(serverId: srvId, candidate: cand)
            onMountedSubtitle(sub.localPath)
        } catch {
            vm.errorMessage = "下载字幕失败：\(vm.describeError(error))"
        }
    }
}

struct AppleSeriesSkipRuleSheet: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    @Environment(\.dismiss) private var dismiss
    let seriesKey: String

    @State private var introSec: Double = 0
    @State private var outroSec: Double = 0

    var body: some View {
        NavigationStack {
            Form {
                Section("本剧固定跳过片头秒数") {
                    HStack {
                        Text("片头时长：\(Int(introSec)) 秒")
                        Spacer()
                        Button("-5s") { introSec = max(0, introSec - 5) }
                        Button("+5s") { introSec = min(300, introSec + 5) }
                    }
                }
                Section("本剧固定片尾连播提前秒数") {
                    HStack {
                        Text("片尾时长：\(Int(outroSec)) 秒")
                        Spacer()
                        Button("-5s") { outroSec = max(0, outroSec - 5) }
                        Button("+5s") { outroSec = min(300, outroSec + 5) }
                    }
                }
                Section {
                    Button("保存本剧跳过规则") {
                        vm.runtime?.setSeriesSkipRule(
                            seriesKey: seriesKey,
                            introSkipSec: UInt32(introSec),
                            outroSkipSec: UInt32(outroSec)
                        )
                        vm.bannerMessage = "已保存本剧自定义片头/片尾跳过规则"
                        dismiss()
                    }
                }
            }
            .navigationTitle("单剧跳片头/片尾设置")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消") { dismiss() }
                }
            }
            .onAppear {
                if let existing = vm.runtime?.getSeriesSkipRule(seriesKey: seriesKey) {
                    introSec = Double(existing.introSkipSec)
                    outroSec = Double(existing.outroSkipSec)
                }
            }
        }
    }
}

struct AVPlayerContainerView: UIViewControllerRepresentable {
    @ObservedObject var controller: ApplePlayerController
    let hasEpisodes: Bool
    let onOpenEpisodes: () -> Void
    let onOpenSubtitles: () -> Void
    let onSwitchEngine: () -> Void

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let vc = AVPlayerViewController()
        vc.player = controller.player
        vc.allowsPictureInPicturePlayback = true
        #if !os(tvOS)
        vc.canStartPictureInPictureAutomaticallyFromInline = true
        #endif
        applyTvTransportMenu(to: vc)
        return vc
    }

    func updateUIViewController(_ uiViewController: AVPlayerViewController, context: Context) {
        if uiViewController.player !== controller.player {
            uiViewController.player = controller.player
        }
        applyTvTransportMenu(to: uiViewController)
    }

    private func applyTvTransportMenu(to vc: AVPlayerViewController) {
        #if os(tvOS)
        var items: [UIMenuElement] = []
        if hasEpisodes {
            items.append(
                UIAction(title: "选集列表", image: UIImage(systemName: "list.number")) { _ in
                    onOpenEpisodes()
                }
            )
        }
        items.append(
            UIAction(title: "在线字幕", image: UIImage(systemName: "captions.bubble")) { _ in
                onOpenSubtitles()
            }
        )
        if ApplePlaybackEngineKind.isMpvCompiledIn {
            items.append(
                UIAction(title: "切换 MPV Metal 引擎", image: UIImage(systemName: "cpu.fill")) { _ in
                    onSwitchEngine()
                }
            )
        }
        if !controller.danmakuComments.isEmpty {
            let toggleAction = UIAction(
                title: controller.danmakuEnabled
                    ? "关闭弹幕 (\(controller.danmakuComments.count))"
                    : "开启弹幕 (\(controller.danmakuComments.count))",
                image: UIImage(systemName: controller.danmakuEnabled ? "captions.bubble.fill" : "captions.bubble")
            ) { _ in
                controller.danmakuEnabled.toggle()
            }
            items.append(toggleAction)
        }
        if controller.liveStreamUrls.count > 1 {
            let routeActions = controller.liveStreamUrls.enumerated().map { idx, _ in
                UIAction(
                    title: "直播源 #\(idx + 1)",
                    state: idx == controller.activeLiveSourceIndex ? .on : .off
                ) { _ in
                    controller.switchLiveSource(to: idx)
                }
            }
            let routeMenu = UIMenu(
                title: "切换直播源",
                image: UIImage(systemName: "antenna.radiowaves.left.and.right"),
                children: routeActions
            )
            items.append(routeMenu)
        }
        vc.transportBarCustomMenuItems = items
        #endif
    }
}

struct DanmakuCanvasOverlay: View {
    let currentTimeSec: Double
    let comments: [FfiDanmakuItem]

    private let windowDuration: Double = 8.5
    private let laneCount = 11

    var body: some View {
        TimelineView(.animation) { _ in
            Canvas { context, size in
                let t = currentTimeSec
                guard t.isFinite && t >= 0 && size.width > 40 && !comments.isEmpty else { return }
                let laneHeight: CGFloat = 30
                let topInset: CGFloat = 56
                let minTime = t - windowDuration

                var lo = 0
                var hi = comments.count
                while lo < hi {
                    let mid = (lo + hi) >> 1
                    if comments[mid].timeSec < minTime {
                        lo = mid + 1
                    } else {
                        hi = mid
                    }
                }

                for idx in lo..<comments.count {
                    let dm = comments[idx]
                    if dm.timeSec > t {
                        break
                    }
                    let elapsed = t - dm.timeSec
                    if elapsed < 0 || elapsed > windowDuration {
                        continue
                    }

                    let r = Double((dm.colorRgb >> 16) & 0xFF) / 255.0
                    let g = Double((dm.colorRgb >> 8) & 0xFF) / 255.0
                    let b = Double(dm.colorRgb & 0xFF) / 255.0
                    let textColor = Color(red: r, green: g, blue: b)

                    let text = Text(dm.text)
                        .font(.system(size: 21, weight: .semibold))
                        .foregroundColor(textColor)
                    let shadow = Text(dm.text)
                        .font(.system(size: 21, weight: .semibold))
                        .foregroundColor(.black.opacity(0.85))

                    let resolvedText = context.resolve(text)
                    let resolvedShadow = context.resolve(shadow)
                    let textSize = resolvedText.measure(in: size)

                    let x: CGFloat
                    let y: CGFloat
                    if dm.mode == 4 {
                        if elapsed > 4.2 { continue }
                        x = (size.width - textSize.width) / 2.0
                        y = max(topInset, size.height - 88 - CGFloat(idx % 5) * laneHeight)
                    } else if dm.mode == 5 {
                        if elapsed > 4.2 { continue }
                        x = (size.width - textSize.width) / 2.0
                        y = topInset + CGFloat(idx % 5) * laneHeight
                    } else {
                        let progress = elapsed / windowDuration
                        let totalTravel = size.width + textSize.width + 40
                        x = size.width - CGFloat(progress) * totalTravel
                        y = topInset + CGFloat(idx % laneCount) * laneHeight
                    }

                    context.draw(resolvedShadow, at: CGPoint(x: x + 1.5, y: y + 1.5), anchor: .topLeading)
                    context.draw(resolvedText, at: CGPoint(x: x, y: y), anchor: .topLeading)
                }
            }
        }
    }
}
