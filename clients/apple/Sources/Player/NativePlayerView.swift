import AVFoundation
import AVKit
import MediaPlayer
import SwiftUI
import UIKit

@MainActor
final class ApplePlayerController: ObservableObject {
    let player = AVPlayer()

    @Published var currentTimeSec: Double = 0
    @Published var danmakuEnabled = true
    @Published var danmakuComments: [FfiDanmakuItem] = []
    @Published var activeLiveSourceIndex: Int = 0
    @Published var liveStreamUrls: [String] = []
    @Published var statusNotice: String?

    private final class ObserverBag: @unchecked Sendable {
        var timeObserverToken: Any?
        var itemStatusObservation: NSKeyValueObservation?
    }

    private let observers = ObserverBag()
    private var lastReportedSec: Double = -999
    private var didStart = false
    private var didTeardown = false
    private var ticket: ActivePlaybackTicket?
    private var runtimeRef: LuminaCoreRuntime?

    deinit {
        if let tok = observers.timeObserverToken {
            player.removeTimeObserver(tok)
        }
        observers.itemStatusObservation?.invalidate()
    }

    func start(ticket: ActivePlaybackTicket, runtime: LuminaCoreRuntime?) {
        guard !didStart else { return }
        didStart = true
        self.ticket = ticket
        self.runtimeRef = runtime

        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
        try? AVAudioSession.sharedInstance().setActive(true)

        if case .liveTv(_, _, let primary, let backups) = ticket.sourceKind {
            liveStreamUrls = [primary] + backups
        } else {
            liveStreamUrls = [ticket.playbackUrl.absoluteString]
        }

        loadCurrentStreamItem(url: ticket.playbackUrl, seekToStart: ticket.startPositionSec > 1.5)
        publishNowPlayingInfo(for: ticket)

        let interval = CMTime(seconds: 1.0, preferredTimescale: 600)
        observers.timeObserverToken = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { [weak self] time in
            Task { @MainActor [weak self] in
                self?.handleTimeTick(time)
            }
        }

        if let dmQuery = ticket.danmakuQuery, let rt = runtime {
            Task {
                if let matched = try? await rt.autoMatchDanmaku(query: dmQuery), matched.matched {
                    self.danmakuComments = matched.comments
                }
            }
        }
    }

    func switchLiveSource(to index: Int) {
        guard index >= 0 && index < liveStreamUrls.count,
              let nextURL = URL(string: liveStreamUrls[index])
        else { return }
        activeLiveSourceIndex = index
        statusNotice = "已切换至直播线路 #\(index + 1)"
        loadCurrentStreamItem(url: nextURL, seekToStart: false)
    }

    private func loadCurrentStreamItem(url: URL, seekToStart: Bool) {
        observers.itemStatusObservation?.invalidate()
        let asset: AVURLAsset
        if !url.isFileURL, let headers = ticket?.httpHeaders, !headers.isEmpty {
            asset = AVURLAsset(url: url, options: ["AVURLAssetHTTPHeaderFieldsKey": headers])
        } else {
            asset = AVURLAsset(url: url)
        }
        let item = AVPlayerItem(asset: asset)
        if let ticket {
            item.externalMetadata = buildExternalMetadata(for: ticket)
        }

        observers.itemStatusObservation = item.observe(\.status, options: [.new]) { [weak self] observedItem, _ in
            Task { @MainActor [weak self] in
                guard let self else { return }
                if observedItem.status == .failed {
                    self.handleItemFailure()
                }
            }
        }

        player.replaceCurrentItem(with: item)
        if seekToStart, let ticket, ticket.startPositionSec > 1.5 {
            let start = CMTime(seconds: ticket.startPositionSec, preferredTimescale: 600)
            player.seek(to: start, toleranceBefore: .zero, toleranceAfter: .zero)
            currentTimeSec = ticket.startPositionSec
        }
        player.play()
    }

    private func handleItemFailure() {
        let nextIdx = activeLiveSourceIndex + 1
        if liveStreamUrls.count > 1 && nextIdx < liveStreamUrls.count,
           let backupURL = URL(string: liveStreamUrls[nextIdx])
        {
            activeLiveSourceIndex = nextIdx
            statusNotice = "当前直播源不可用，已自动切换至备用源 #\(nextIdx + 1)"
            loadCurrentStreamItem(url: backupURL, seekToStart: false)
        }
    }

    private func handleTimeTick(_ time: CMTime) {
        let sec = CMTimeGetSeconds(time)
        guard sec.isFinite && sec >= 0 else { return }
        currentTimeSec = sec
        if abs(sec - lastReportedSec) >= 10.0 {
            lastReportedSec = sec
            let paused = player.timeControlStatus != .playing
            reportProgress(positionSec: sec, paused: paused, stopped: false)
        }
    }

    func teardownAndReportStop() {
        guard !didTeardown else { return }
        didTeardown = true

        let playerSec = CMTimeGetSeconds(player.currentTime())
        let finalSec = playerSec.isFinite ? max(currentTimeSec, playerSec) : currentTimeSec

        if let tok = observers.timeObserverToken {
            player.removeTimeObserver(tok)
            observers.timeObserverToken = nil
        }
        observers.itemStatusObservation?.invalidate()
        observers.itemStatusObservation = nil

        player.pause()
        player.replaceCurrentItem(with: nil)
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil

        if finalSec.isFinite && finalSec > 0.5 {
            reportProgress(positionSec: finalSec, paused: true, stopped: true)
        }
    }

    private func reportProgress(positionSec: Double, paused: Bool, stopped: Bool) {
        guard let rt = runtimeRef, let ticket else { return }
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
        case .externalWebDav(let ext):
            let dur = ticket.durationSec > 0 ? ticket.durationSec : max(positionSec, 0)
            rt.reportExternalWatchProgress(
                groupId: ext.groupId,
                episodeId: ext.episodeId,
                positionSec: positionSec,
                durationSec: dur
            )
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

    private var showSkipIntro: Bool {
        guard let start = ticket.introStartSec, let end = ticket.introEndSec, end > start else {
            return false
        }
        return controller.currentTimeSec >= start && controller.currentTimeSec < end - 1.0
    }

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()

            AVPlayerContainerView(controller: controller)
                .ignoresSafeArea()

            if controller.danmakuEnabled && !controller.danmakuComments.isEmpty {
                DanmakuCanvasOverlay(player: controller.player, comments: controller.danmakuComments)
                    .ignoresSafeArea()
                    .allowsHitTesting(false)
            }

            VStack {
                #if !os(tvOS)
                HStack(spacing: 12) {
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

                    Spacer()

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
                            .padding(.horizontal, 14)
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
                                    ? "弹幕开 (\(controller.danmakuComments.count))"
                                    : "弹幕关",
                                systemImage: controller.danmakuEnabled
                                    ? "captions.bubble.fill"
                                    : "captions.bubble"
                            )
                            .font(.caption.bold())
                            .padding(.horizontal, 14)
                            .padding(.vertical, 8)
                            .background(.ultraThinMaterial, in: Capsule())
                            .foregroundStyle(.white)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 24)
                .padding(.top, 18)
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

                if showSkipIntro, let introEnd = ticket.introEndSec {
                    HStack {
                        Spacer()
                        Button {
                            let target = CMTime(seconds: introEnd, preferredTimescale: 600)
                            controller.player.seek(to: target, toleranceBefore: .zero, toleranceAfter: .zero)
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
                    .padding(.horizontal, 28)
                    .padding(.bottom, 96)
                }
            }
        }
        .onAppear {
            controller.start(ticket: ticket, runtime: vm.runtime)
        }
        .onDisappear {
            controller.teardownAndReportStop()
        }
    }
}

struct AVPlayerContainerView: UIViewControllerRepresentable {
    @ObservedObject var controller: ApplePlayerController

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let vc = AVPlayerViewController()
        vc.player = controller.player
        vc.allowsPictureInPicturePlayback = true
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
    let player: AVPlayer
    let comments: [FfiDanmakuItem]

    private let windowDuration: Double = 8.5
    private let laneCount = 11

    var body: some View {
        TimelineView(.animation) { _ in
            Canvas { context, size in
                let t = CMTimeGetSeconds(player.currentTime())
                guard t.isFinite && t >= 0 && size.width > 40 && !comments.isEmpty else { return }
                let laneHeight: CGFloat = 30
                let topInset: CGFloat = 56
                let minTime = t - windowDuration

                // Binary search (`O(log N)`) for the first comment inside `[t - windowDuration, t]`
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
