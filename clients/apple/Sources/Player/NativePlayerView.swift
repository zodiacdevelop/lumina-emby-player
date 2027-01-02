import AVFoundation
import AVKit
import MediaPlayer
import SwiftUI

struct NativePlayerView: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    @Environment(\.dismiss) private var dismiss
    let ticket: ActivePlaybackTicket

    @State private var player = AVPlayer()
    @State private var timeObserverToken: Any?
    @State private var currentTimeSec: Double = 0
    @State private var lastReportedSec: Double = -999
    @State private var danmakuEnabled = true
    @State private var danmakuComments: [FfiDanmakuItem] = []
    @State private var danmakuBadge: String?

    private var showSkipIntro: Bool {
        guard let start = ticket.introStartSec, let end = ticket.introEndSec, end > start else {
            return false
        }
        return currentTimeSec >= start && currentTimeSec < end - 1.0
    }

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()

            AVPlayerContainerView(player: player)
                .ignoresSafeArea()

            if danmakuEnabled && !danmakuComments.isEmpty {
                DanmakuCanvasOverlay(player: player, comments: danmakuComments)
                    .ignoresSafeArea()
                    .allowsHitTesting(false)
            }

            VStack {
                HStack(spacing: 12) {
                    #if !os(tvOS)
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
                    #endif

                    Spacer()

                    if !danmakuComments.isEmpty {
                        Button {
                            danmakuEnabled.toggle()
                        } label: {
                            Label(
                                danmakuEnabled ? "弹幕开 (\(danmakuComments.count))" : "弹幕关",
                                systemImage: danmakuEnabled ? "captions.bubble.fill" : "captions.bubble"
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

                Spacer()

                if showSkipIntro, let introEnd = ticket.introEndSec {
                    HStack {
                        Spacer()
                        Button {
                            let target = CMTime(seconds: introEnd, preferredTimescale: 600)
                            player.seek(to: target, toleranceBefore: .zero, toleranceAfter: .zero)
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
            startPlaybackSession()
        }
        .onDisappear {
            teardownAndReportStop()
        }
    }

    private func startPlaybackSession() {
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
        try? AVAudioSession.sharedInstance().setActive(true)

        let asset = AVURLAsset(url: ticket.playbackUrl)
        let item = AVPlayerItem(asset: asset)
        item.externalMetadata = buildExternalMetadata()
        player.replaceCurrentItem(with: item)

        if ticket.startPositionSec > 1.5 {
            let start = CMTime(seconds: ticket.startPositionSec, preferredTimescale: 600)
            player.seek(to: start, toleranceBefore: .zero, toleranceAfter: .zero)
            currentTimeSec = ticket.startPositionSec
        }

        player.play()
        publishNowPlayingInfo()

        let interval = CMTime(seconds: 1.0, preferredTimescale: 600)
        timeObserverToken = player.addPeriodicTimeObserver(forInterval: interval, queue: .main) { time in
            let sec = CMTimeGetSeconds(time)
            guard sec.isFinite && sec >= 0 else { return }
            currentTimeSec = sec
            if abs(sec - lastReportedSec) >= 10.0 {
                lastReportedSec = sec
                let paused = player.timeControlStatus != .playing
                reportProgress(positionSec: sec, paused: paused, stopped: false)
            }
        }

        if let dmQuery = ticket.danmakuQuery, let rt = vm.runtime {
            Task {
                if let matched = try? await rt.autoMatchDanmaku(query: dmQuery), matched.matched {
                    danmakuComments = matched.comments
                    danmakuBadge = matched.matchedTitle
                }
            }
        }
    }

    private func teardownAndReportStop() {
        let finalSec = max(currentTimeSec, CMTimeGetSeconds(player.currentTime()))
        if let tok = timeObserverToken {
            player.removeTimeObserver(tok)
            timeObserverToken = nil
        }
        player.pause()
        player.replaceCurrentItem(with: nil)
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
        if finalSec.isFinite && finalSec > 0 {
            reportProgress(positionSec: finalSec, paused: true, stopped: true)
        }
    }

    private func reportProgress(positionSec: Double, paused: Bool, stopped: Bool) {
        guard let rt = vm.runtime else { return }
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
            Task {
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

    private func buildExternalMetadata() -> [AVMetadataItem] {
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

    private func publishNowPlayingInfo() {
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

struct AVPlayerContainerView: UIViewControllerRepresentable {
    let player: AVPlayer

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let vc = AVPlayerViewController()
        vc.player = player
        vc.allowsPictureInPicturePlayback = true
        return vc
    }

    func updateUIViewController(_ uiViewController: AVPlayerViewController, context: Context) {
        if uiViewController.player !== player {
            uiViewController.player = player
        }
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
                guard t.isFinite && t >= 0 && size.width > 40 else { return }
                let laneHeight: CGFloat = 30
                let topInset: CGFloat = 56

                for (idx, dm) in comments.enumerated() {
                    let elapsed = t - dm.timeSec
                    if elapsed < 0 || elapsed > windowDuration {
                        continue
                    }

                    let r = Double((dm.colorRgb >> 16) & 0xFF) / 255.0
                    let g = Double((dm.colorRgb >> 8) & 0xFF) / 255.0
                    let b = Double(dm.colorRgb & 0xFF) / 255.0
                    let textColor = Color(red: r, green: g, blue: b)

                    let lane = idx % laneCount
                    let y = topInset + CGFloat(lane) * laneHeight
                    let progress = elapsed / windowDuration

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
                    if dm.mode == 4 || dm.mode == 5 {
                        if elapsed > 4.2 { continue }
                        x = (size.width - textSize.width) / 2.0
                    } else {
                        let totalTravel = size.width + textSize.width + 40
                        x = size.width - CGFloat(progress) * totalTravel
                    }

                    context.draw(resolvedShadow, at: CGPoint(x: x + 1.5, y: y + 1.5), anchor: .topLeading)
                    context.draw(resolvedText, at: CGPoint(x: x, y: y), anchor: .topLeading)
                }
            }
        }
    }
}
