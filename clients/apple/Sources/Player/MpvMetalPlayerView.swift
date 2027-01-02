import AVFoundation
import AVKit
import CoreMedia
import Foundation
import QuartzCore
import SwiftUI
import UIKit

#if canImport(Libmpv)
import Libmpv
#endif

enum ApplePlaybackEngineKind: String, CaseIterable, Identifiable {
    case avplayer
    case mpv

    var id: String { rawValue }

    var badgeTitle: String {
        switch self {
        case .avplayer:
            return "AVPlayer"
        case .mpv:
            return "MPV Metal"
        }
    }

    static var isMpvCompiledIn: Bool {
        #if canImport(Libmpv)
        return true
        #else
        return false
        #endif
    }
}

// MARK: - tvOS 17+ HDMI Auto Frame Rate & Dynamic Range Criteria Manager (AFR)

enum TvDisplayCriteriaCoordinator {
    @MainActor
    static func applyIfSupported(
        enabled: Bool,
        fps: Double?,
        dynamicRange: String,
        avAsset: AVAsset? = nil
    ) {
        #if os(tvOS)
        guard enabled else { return }
        guard let window = activeTvWindow() else { return }
        let displayMgr = window.avDisplayManager

        if let asset = avAsset {
            Task { @MainActor in
                if let assetCriteria = try? await asset.load(.preferredDisplayCriteria) {
                    displayMgr.preferredDisplayCriteria = assetCriteria
                    return
                }
                if let synthetic = makeSyntheticCriteria(fps: fps, dynamicRange: dynamicRange) {
                    displayMgr.preferredDisplayCriteria = synthetic
                }
            }
            return
        }

        if let synthetic = makeSyntheticCriteria(fps: fps, dynamicRange: dynamicRange) {
            displayMgr.preferredDisplayCriteria = synthetic
        }
        #endif
    }

    @MainActor
    static func resetToSystemDefault() {
        #if os(tvOS)
        activeTvWindow()?.avDisplayManager.preferredDisplayCriteria = nil
        #endif
    }

    #if os(tvOS)
    @MainActor
    private static func activeTvWindow() -> UIWindow? {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
            .first(where: \.isKeyWindow)
            ?? UIApplication.shared.connectedScenes
                .compactMap { $0 as? UIWindowScene }
                .flatMap(\.windows)
                .first
    }

    private static func makeSyntheticCriteria(fps: Double?, dynamicRange: String) -> AVDisplayCriteria? {
        let rate = Float(fps ?? 23.976)
        guard rate > 10.0 && rate <= 120.0 else { return nil }

        let dr = dynamicRange.lowercased()
        let isHdr = dr == "dovi" || dr == "hdr10" || dr == "hlg"
        let primaries: CFString = isHdr
            ? kCMFormatDescriptionColorPrimaries_ITU_R_2020
            : kCMFormatDescriptionColorPrimaries_ITU_R_709_2
        let matrix: CFString = isHdr
            ? kCMFormatDescriptionYCbCrMatrix_ITU_R_2020
            : kCMFormatDescriptionYCbCrMatrix_ITU_R_709_2
        let transfer: CFString
        if dr == "hlg" {
            transfer = kCMFormatDescriptionTransferFunction_ITU_R_2100_HLG
        } else if dr == "dovi" || dr == "hdr10" {
            transfer = kCMFormatDescriptionTransferFunction_SMPTE_ST_2084_PQ
        } else {
            transfer = kCMFormatDescriptionTransferFunction_ITU_R_709_2
        }

        let extensions: [CFString: Any] = [
            kCMFormatDescriptionExtension_ColorPrimaries: primaries,
            kCMFormatDescriptionExtension_YCbCrMatrix: matrix,
            kCMFormatDescriptionExtension_TransferFunction: transfer,
        ]

        var formatDesc: CMVideoFormatDescription?
        let status = CMVideoFormatDescriptionCreate(
            allocator: kCFAllocatorDefault,
            codecType: kCMVideoCodecType_HEVC,
            width: 3840,
            height: 2160,
            extensions: extensions as CFDictionary,
            formatDescriptionOut: &formatDesc
        )
        guard status == noErr, let formatDesc else { return nil }
        return AVDisplayCriteria(refreshRate: rate, formatDescription: formatDesc)
    }
    #endif
}

// MARK: - MoltenVK / Metal Layer with 1x1 Drawable Flicker Workaround & EDR Support

final class LuminaMetalLayer: CAMetalLayer {
    override var drawableSize: CGSize {
        get { super.drawableSize }
        set {
            if Int(newValue.width) > 1 && Int(newValue.height) > 1 {
                super.drawableSize = newValue
            }
        }
    }

    #if !os(tvOS)
    override var wantsExtendedDynamicRangeContent: Bool {
        get { super.wantsExtendedDynamicRangeContent }
        set {
            if Thread.isMainThread {
                super.wantsExtendedDynamicRangeContent = newValue
            } else {
                DispatchQueue.main.sync {
                    super.wantsExtendedDynamicRangeContent = newValue
                }
            }
        }
    }
    #endif
}

// MARK: - Embedded MPVKit (libmpv + Metal + VideoToolbox) View Controller

final class MpvMetalViewController: UIViewController {
    let metalLayer = LuminaMetalLayer()

    var onTimeUpdate: ((Double, Double, Bool) -> Void)?
    var onEndOfFile: (() -> Void)?
    var onStreamFailed: (() -> Void)?

    #if canImport(Libmpv)
    private var mpv: OpaquePointer?
    private let eventQueue = DispatchQueue(label: "com.lumina.mpv.events", qos: .userInitiated)
    #endif

    private var pendingUrl: URL?
    private var pendingStartSec: Double = 0
    private var pendingHeaders: [String: String] = [:]
    private var isShuttingDown = false

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black

        metalLayer.frame = view.bounds
        metalLayer.contentsScale = UIScreen.main.nativeScale
        metalLayer.framebufferOnly = true
        metalLayer.backgroundColor = UIColor.black.cgColor
        view.layer.addSublayer(metalLayer)

        setupMpvContext()
        registerLifecycleNotifications()

        if let url = pendingUrl {
            loadStream(url: url, startSec: pendingStartSec, headers: pendingHeaders)
        }
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        metalLayer.frame = view.bounds
        CATransaction.commit()
    }

    deinit {
        NotificationCenter.default.removeObserver(self)
        destroyMpvSynchronously()
    }

    private func registerLifecycleNotifications() {
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleDidEnterBackground),
            name: UIApplication.didEnterBackgroundNotification,
            object: nil
        )
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(handleWillEnterForeground),
            name: UIApplication.willEnterForegroundNotification,
            object: nil
        )
    }

    @objc private func handleDidEnterBackground() {
        #if canImport(Libmpv)
        guard let mpv else { return }
        setFlag("pause", true)
        _ = mpv_set_option_string(mpv, "vid", "no")
        #endif
    }

    @objc private func handleWillEnterForeground() {
        #if canImport(Libmpv)
        guard let mpv else { return }
        _ = mpv_set_option_string(mpv, "vid", "auto")
        #endif
    }

    private func setupMpvContext() {
        #if canImport(Libmpv)
        guard mpv == nil else { return }
        guard let handle = mpv_create() else { return }
        self.mpv = handle

        _ = mpv_request_log_messages(handle, "warn")

        var layerRef = metalLayer
        _ = mpv_set_option(handle, "wid", MPV_FORMAT_INT64, &layerRef)
        _ = mpv_set_option_string(handle, "vo", "gpu-next")
        _ = mpv_set_option_string(handle, "gpu-api", "vulkan")
        _ = mpv_set_option_string(handle, "gpu-context", "moltenvk")
        _ = mpv_set_option_string(handle, "hwdec", "videotoolbox")
        _ = mpv_set_option_string(handle, "video-rotate", "no")
        _ = mpv_set_option_string(handle, "subs-match-os-language", "yes")
        _ = mpv_set_option_string(handle, "subs-fallback", "yes")
        _ = mpv_set_option_string(handle, "demuxer-max-bytes", "134217728")
        _ = mpv_set_option_string(handle, "demuxer-max-back-bytes", "67108864")

        #if !os(tvOS)
        if UIScreen.main.potentialEDRHeadroom > 1.0 {
            metalLayer.wantsExtendedDynamicRangeContent = true
            _ = mpv_set_option_string(handle, "target-colorspace-hint", "yes")
        }
        #endif

        _ = mpv_initialize(handle)

        mpv_observe_property(handle, 1, "time-pos", MPV_FORMAT_DOUBLE)
        mpv_observe_property(handle, 2, "duration", MPV_FORMAT_DOUBLE)
        mpv_observe_property(handle, 3, "pause", MPV_FORMAT_FLAG)

        let rawSelf = UnsafeMutableRawPointer(Unmanaged.passUnretained(self).toOpaque())
        mpv_set_wakeup_callback(
            handle,
            { ctx in
                guard let ctx else { return }
                let instance = Unmanaged<MpvMetalViewController>.fromOpaque(ctx).takeUnretainedValue()
                instance.drainMpvEvents()
            },
            rawSelf
        )
        #endif
    }

    func loadStream(url: URL, startSec: Double, headers: [String: String]) {
        pendingUrl = url
        pendingStartSec = startSec
        pendingHeaders = headers

        #if canImport(Libmpv)
        guard let mpv else { return }
        if !url.isFileURL {
            if let ua = headers["User-Agent"], !ua.isEmpty {
                _ = mpv_set_option_string(mpv, "user-agent", ua)
            }
            let extraLines = headers
                .filter { $0.key.caseInsensitiveCompare("User-Agent") != .orderedSame }
                .map { "\($0.key): \($0.value)" }
            if !extraLines.isEmpty {
                _ = mpv_set_option_string(
                    mpv,
                    "http-header-fields",
                    extraLines.joined(separator: "\r\n")
                )
            }
        }
        if startSec > 1.5 {
            _ = mpv_set_option_string(mpv, "start", String(format: "%.2f", startSec))
        } else {
            _ = mpv_set_option_string(mpv, "start", "none")
        }

        let target = url.isFileURL ? url.path : url.absoluteString
        sendCommand(["loadfile", target, "replace"])
        setFlag("pause", false)
        #endif
    }

    func setPaused(_ paused: Bool) {
        setFlag("pause", paused)
    }

    func togglePause() {
        let nowPaused = getFlag("pause")
        setFlag("pause", !nowPaused)
    }

    func seek(to seconds: Double) {
        sendCommand(["seek", String(format: "%.3f", max(0, seconds)), "absolute", "exact"])
    }

    func setSpeed(_ speed: Double) {
        #if canImport(Libmpv)
        guard let mpv else { return }
        var val = max(0.25, min(4.0, speed))
        _ = mpv_set_property(mpv, "speed", MPV_FORMAT_DOUBLE, &val)
        #endif
    }

    func setVolume(_ volumePct: Double) {
        #if canImport(Libmpv)
        guard let mpv else { return }
        var val = max(0.0, min(150.0, volumePct))
        _ = mpv_set_property(mpv, "volume", MPV_FORMAT_DOUBLE, &val)
        #endif
    }

    func setSubtitleDelay(_ delaySec: Double) {
        #if canImport(Libmpv)
        guard let mpv else { return }
        var val = delaySec
        _ = mpv_set_property(mpv, "sub-delay", MPV_FORMAT_DOUBLE, &val)
        #endif
    }

    func addExternalSubtitle(filePath: String) {
        sendCommand(["sub-add", filePath, "select"])
    }

    func cycleAudioTrack() -> String {
        sendCommand(["cycle", "aid"])
        return getString("current-tracks/audio/title")
            ?? getString("current-tracks/audio/lang")
            ?? "已切换音轨"
    }

    func cycleSubtitleTrack() -> String {
        sendCommand(["cycle", "sid"])
        return getString("current-tracks/sub/title")
            ?? getString("current-tracks/sub/lang")
            ?? "已切换字幕轨"
    }

    func shutdown() {
        guard !isShuttingDown else { return }
        isShuttingDown = true
        destroyMpvSynchronously()
    }

    private func destroyMpvSynchronously() {
        #if canImport(Libmpv)
        guard let handle = mpv else { return }
        mpv = nil
        mpv_set_wakeup_callback(handle, nil, nil)
        mpv_terminate_destroy(handle)
        #endif
    }

    #if canImport(Libmpv)
    private func drainMpvEvents() {
        eventQueue.async { [weak self] in
            guard let self else { return }
            while !self.isShuttingDown, let handle = self.mpv {
                guard let eventPtr = mpv_wait_event(handle, 0) else { break }
                let event = eventPtr.pointee
                if event.event_id == MPV_EVENT_NONE {
                    break
                }
                switch event.event_id {
                case MPV_EVENT_PROPERTY_CHANGE:
                    let pos = self.getDouble("time-pos")
                    let dur = self.getDouble("duration")
                    let paused = self.getFlag("pause")
                    DispatchQueue.main.async { [weak self] in
                        self?.onTimeUpdate?(pos, dur, paused)
                    }
                case MPV_EVENT_END_FILE:
                    if let dataPtr = event.data {
                        let endFile = dataPtr.assumingMemoryBound(to: mpv_event_end_file.self).pointee
                        if endFile.reason == MPV_END_FILE_REASON_EOF {
                            DispatchQueue.main.async { [weak self] in
                                self?.onEndOfFile?()
                            }
                        } else if endFile.reason == MPV_END_FILE_REASON_ERROR {
                            DispatchQueue.main.async { [weak self] in
                                self?.onStreamFailed?()
                            }
                        }
                    }
                default:
                    break
                }
            }
        }
    }

    private func sendCommand(_ args: [String]) {
        guard let mpv, !args.isEmpty else { return }
        var cStrings: [UnsafeMutablePointer<CChar>?] = args.map { strdup($0) }
        cStrings.append(nil)
        defer {
            for ptr in cStrings where ptr != nil {
                free(ptr)
            }
        }
        var constPtrs: [UnsafePointer<CChar>?] = cStrings.map { ptr in
            ptr.map { UnsafePointer($0) }
        }
        _ = mpv_command(mpv, &constPtrs)
    }

    private func getDouble(_ name: String) -> Double {
        guard let mpv else { return 0 }
        var val: Double = 0
        mpv_get_property(mpv, name, MPV_FORMAT_DOUBLE, &val)
        return val
    }

    private func getFlag(_ name: String) -> Bool {
        guard let mpv else { return false }
        var val: Int64 = 0
        mpv_get_property(mpv, name, MPV_FORMAT_FLAG, &val)
        return val != 0
    }

    private func setFlag(_ name: String, _ flag: Bool) {
        guard let mpv else { return }
        var val: Int64 = flag ? 1 : 0
        _ = mpv_set_property(mpv, name, MPV_FORMAT_FLAG, &val)
    }

    private func getString(_ name: String) -> String? {
        guard let mpv, let cstr = mpv_get_property_string(mpv, name) else { return nil }
        defer { mpv_free(cstr) }
        return String(cString: cstr)
    }
    #else
    private func getFlag(_ name: String) -> Bool { false }
    private func setFlag(_ name: String, _ flag: Bool) {}
    #endif
}

struct MpvMetalContainerView: UIViewControllerRepresentable {
    let url: URL
    let startPositionSec: Double
    let httpHeaders: [String: String]
    let coordinatorBox: MpvControllerWeakBox
    var onTimeUpdate: (Double, Double, Bool) -> Void
    var onEndOfFile: () -> Void
    var onStreamFailed: () -> Void

    func makeUIViewController(context: Context) -> MpvMetalViewController {
        let vc = MpvMetalViewController()
        vc.onTimeUpdate = onTimeUpdate
        vc.onEndOfFile = onEndOfFile
        vc.onStreamFailed = onStreamFailed
        coordinatorBox.vc = vc
        vc.loadStream(url: url, startSec: startPositionSec, headers: httpHeaders)
        return vc
    }

    func updateUIViewController(_ uiViewController: MpvMetalViewController, context: Context) {
        coordinatorBox.vc = uiViewController
        uiViewController.onTimeUpdate = onTimeUpdate
        uiViewController.onEndOfFile = onEndOfFile
        uiViewController.onStreamFailed = onStreamFailed
    }
}

@MainActor
final class MpvControllerWeakBox {
    weak var vc: MpvMetalViewController?
}
