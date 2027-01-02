import SwiftUI

struct ExternalSourcesView: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    @State private var showAddForm = false
    @State private var kind = "openlist"
    @State private var name = ""
    @State private var endpoint = "http://"
    @State private var username = ""
    @State private var password = ""
    @State private var isBusy = false
    @State private var fixMatchTarget: FfiExternalMediaGroup?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                HStack(spacing: 12) {
                    Button {
                        showAddForm.toggle()
                    } label: {
                        Label(showAddForm ? "收起表单" : "添加存储源 (OpenList / WebDAV / SMB)", systemImage: "plus.circle.fill")
                            .font(.subheadline.bold())
                            .padding(.horizontal, 16)
                            .padding(.vertical, 10)
                            .background(LuminaPalette.accent, in: Capsule())
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)

                    if !vm.externalState.groups.isEmpty {
                        Button {
                            isBusy = true
                            Task {
                                await vm.rescrapeTmdb()
                                isBusy = false
                            }
                        } label: {
                            Label("TMDB 自动刮削海报", systemImage: "sparkles")
                                .font(.subheadline.weight(.semibold))
                                .padding(.horizontal, 16)
                                .padding(.vertical, 10)
                                .background(LuminaPalette.surface, in: Capsule())
                                .foregroundStyle(.white)
                        }
                        .buttonStyle(.plain)
                        .disabled(isBusy)
                    }
                }
                .padding(.horizontal, 20)

                if showAddForm {
                    VStack(alignment: .leading, spacing: 12) {
                        Text("挂载直连存储（OpenList v3 极速直链 / WebDAV / SMB 2&3 免挂载）")
                            .font(.headline)

                        Picker("存储协议", selection: $kind) {
                            Text("OpenList / Alist").tag("openlist")
                            Text("WebDAV").tag("webdav")
                            Text("SMB 2/3 NAS").tag("smb")
                        }
                        .pickerStyle(.segmented)
                        .onChange(of: kind) { _, nextKind in
                            endpoint = nextKind == "smb" ? "smb://" : "http://"
                        }

                        TextField("显示名称（选填）", text: $name)
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                        TextField(
                            kind == "openlist"
                                ? "如 http://192.168.1.10:5244/Movies"
                                : (kind == "smb"
                                    ? "如 smb://192.168.1.10/Media/Movies"
                                    : "如 https://nas.example.com:5006/Movies/"),
                            text: $endpoint
                        )
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .padding(11)
                        .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                        TextField(kind == "openlist" ? "用户名（填 Token 可留空）" : "用户名（选填 / guest）", text: $username)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                        SecureField("密码或 API Token（Apple Keychain 硬件加密保存）", text: $password)
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))

                        Button {
                            isBusy = true
                            Task {
                                await vm.addExternalStorageSource(
                                    name: name,
                                    kind: kind,
                                    endpoint: endpoint,
                                    username: username,
                                    password: password
                                )
                                isBusy = false
                                showAddForm = false
                            }
                        } label: {
                            Text(isBusy ? "正在高速扫描目录与元数据…" : "保存并扫描影库")
                                .font(.subheadline.bold())
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 11)
                                .background(LuminaPalette.accent, in: RoundedRectangle(cornerRadius: 12))
                                .foregroundStyle(.white)
                        }
                        .buttonStyle(.plain)
                        .disabled(isBusy || endpoint.count < 7)
                    }
                    .padding(18)
                    .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 18))
                    .padding(.horizontal, 20)
                }

                if !vm.externalState.sources.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("已挂载存储源")
                            .font(.headline)
                            .padding(.horizontal, 20)

                        ForEach(vm.externalState.sources, id: \.id) { src in
                            HStack {
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(src.name).font(.subheadline.bold())
                                    Text("\(src.endpoint) · \(src.itemCount) 部影片")
                                        .font(.caption)
                                        .foregroundStyle(.white.opacity(0.62))
                                }
                                Spacer()
                                Button("移除") {
                                    if let rt = vm.runtime {
                                        vm.externalState = rt.removeExternalSource(sourceId: src.id)
                                    }
                                }
                                .font(.caption.bold())
                                .foregroundStyle(.red)
                            }
                            .padding(14)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 14))
                            .padding(.horizontal, 20)
                        }
                    }
                }

                if !vm.externalState.groups.isEmpty {
                    Text("海报墙归组 (\(vm.externalState.groups.count))")
                        .font(.title3.bold())
                        .padding(.horizontal, 20)

                    ForEach(vm.externalState.groups, id: \.id) { group in
                        VStack(alignment: .leading, spacing: 10) {
                            HStack(alignment: .top, spacing: 14) {
                                RemoteArtworkImage(urlString: group.posterUrl)
                                    .frame(width: 84, height: 126)
                                    .clipShape(RoundedRectangle(cornerRadius: 12))

                                VStack(alignment: .leading, spacing: 6) {
                                    HStack(spacing: 6) {
                                        Text(group.title)
                                            .font(.headline)
                                        ForEach(group.badges.prefix(2), id: \.self) { b in
                                            BadgePill(text: b)
                                        }
                                    }
                                    if let ov = group.overview, !ov.isEmpty {
                                        Text(ov)
                                            .font(.caption)
                                            .foregroundStyle(.white.opacity(0.7))
                                            .lineLimit(3)
                                    }
                                    HStack(spacing: 10) {
                                        Button {
                                            Task {
                                                await vm.launchExternalPlayback(group: group, episode: group.episodes.first)
                                            }
                                        } label: {
                                            Label("免转码直连播放", systemImage: "play.fill")
                                                .font(.caption.bold())
                                                .padding(.horizontal, 14)
                                                .padding(.vertical, 8)
                                                .background(LuminaPalette.accent, in: Capsule())
                                                .foregroundStyle(.white)
                                        }
                                        .buttonStyle(.plain)

                                        Button {
                                            fixMatchTarget = group
                                        } label: {
                                            Label("修正匹配", systemImage: "magnifyingglass")
                                                .font(.caption.bold())
                                                .padding(.horizontal, 12)
                                                .padding(.vertical, 8)
                                                .background(Color.white.opacity(0.08), in: Capsule())
                                                .foregroundStyle(.white)
                                        }
                                        .buttonStyle(.plain)
                                    }
                                    .padding(.top, 4)
                                }
                                Spacer()
                            }

                            if group.episodes.count > 1 {
                                ScrollView(.horizontal, showsIndicators: false) {
                                    HStack(spacing: 8) {
                                        ForEach(group.episodes, id: \.id) { ep in
                                            Button {
                                                Task {
                                                    await vm.launchExternalPlayback(group: group, episode: ep)
                                                }
                                            } label: {
                                                Text(String(format: "S%02dE%02d", ep.seasonNumber, ep.episodeNumber))
                                                    .font(.caption.bold())
                                                    .padding(.horizontal, 12)
                                                    .padding(.vertical, 7)
                                                    .background(LuminaPalette.surface, in: Capsule())
                                                    .foregroundStyle(.white)
                                            }
                                            .buttonStyle(.plain)
                                        }
                                    }
                                }
                            }
                        }
                        .padding(14)
                        .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 16))
                        .padding(.horizontal, 20)
                    }
                }
            }
            .padding(.vertical, 16)
        }
        .background(LuminaPalette.canvasBg.ignoresSafeArea())
        .navigationTitle("挂载存储与刮削")
        .sheet(item: $fixMatchTarget) { targetGroup in
            AppleTmdbFixMatchSheet(group: targetGroup)
        }
    }
}

extension FfiExternalMediaGroup: Identifiable {}

struct AppleTmdbFixMatchSheet: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    @Environment(\.dismiss) private var dismiss
    let group: FfiExternalMediaGroup

    @State private var query = ""
    @State private var yearText = ""
    @State private var candidates: [FfiTmdbCandidate] = []
    @State private var isSearching = false

    var body: some View {
        NavigationStack {
            VStack(spacing: 12) {
                HStack(spacing: 8) {
                    TextField("输入正确片名（中文或原名）", text: $query)
                        .padding(10)
                        .background(Color.secondary.opacity(0.15), in: RoundedRectangle(cornerRadius: 10))
                    TextField("年份", text: $yearText)
                        .frame(width: 76)
                        .padding(10)
                        .background(Color.secondary.opacity(0.15), in: RoundedRectangle(cornerRadius: 10))
                    Button("搜索") {
                        Task { await runSearch() }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(isSearching)
                }
                .padding(.horizontal, 16)
                .padding(.top, 10)

                if isSearching {
                    ProgressView("正在搜索 TMDB…").padding(.top, 24)
                    Spacer()
                } else {
                    List(candidates, id: \.tmdbId) { cand in
                        Button {
                            if let rt = vm.runtime,
                               let next = try? rt.applyManualTmdbMatch(groupId: group.id, candidate: cand)
                            {
                                vm.externalState = next
                                vm.bannerMessage = "已绑定 TMDB 元数据：\(cand.title)"
                                dismiss()
                            }
                        } label: {
                            HStack(spacing: 12) {
                                RemoteArtworkImage(urlString: cand.posterUrl)
                                    .frame(width: 48, height: 72)
                                    .clipShape(RoundedRectangle(cornerRadius: 8))
                                VStack(alignment: .leading, spacing: 4) {
                                    Text("\(cand.title)\(cand.year.map { " (\($0))" } ?? "")")
                                        .font(.subheadline.bold())
                                    if let ov = cand.overview, !ov.isEmpty {
                                        Text(ov)
                                            .font(.caption)
                                            .foregroundStyle(.secondary)
                                            .lineLimit(2)
                                    }
                                }
                            }
                        }
                    }
                }
            }
            .navigationTitle("手动修正 TMDB 匹配")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("关闭") { dismiss() }
                }
            }
            .onAppear {
                query = group.title
                if let y = group.year {
                    yearText = String(y)
                }
                Task { await runSearch() }
            }
        }
    }

    private func runSearch() async {
        guard let rt = vm.runtime else { return }
        let kw = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !kw.isEmpty else { return }
        isSearching = true
        defer { isSearching = false }
        let yr = UInt32(yearText.trimmingCharacters(in: .whitespaces))
        do {
            candidates = try await rt.searchTmdbCandidates(
                mediaType: group.mediaType,
                query: kw,
                year: yr
            )
        } catch {
            vm.errorMessage = vm.describeError(error)
        }
    }
}

struct LiveTvView: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    @State private var selectedGroup = "全部"
    @State private var showImport = false
    @State private var subName = "IPTV 订阅"
    @State private var m3uUrl = "https://"
    @State private var epgUrl = ""
    @State private var isImporting = false

    private var filteredChannels: [FfiLiveChannelItem] {
        if selectedGroup == "收藏" {
            return vm.liveTvState.channels.filter(\.isFavorite)
        }
        if selectedGroup == "全部" {
            return vm.liveTvState.channels
        }
        return vm.liveTvState.channels.filter { $0.group == selectedGroup }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                HStack(spacing: 12) {
                    Button {
                        showImport.toggle()
                    } label: {
                        Label("导入 M3U / TXT 订阅", systemImage: "plus.circle.fill")
                            .font(.subheadline.bold())
                            .padding(.horizontal, 16)
                            .padding(.vertical, 10)
                            .background(LuminaPalette.accent, in: Capsule())
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)

                    if !vm.liveTvState.subscriptions.isEmpty {
                        Button {
                            Task {
                                if let rt = vm.runtime {
                                    vm.liveTvState = (try? await rt.refreshIptvEpg()) ?? vm.liveTvState
                                }
                            }
                        } label: {
                            Label("刷新 XMLTV 节目单", systemImage: "clock.arrow.circlepath")
                                .font(.subheadline.weight(.semibold))
                                .padding(.horizontal, 14)
                                .padding(.vertical, 10)
                                .background(LuminaPalette.surface, in: Capsule())
                                .foregroundStyle(.white)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 20)

                if showImport {
                    VStack(spacing: 10) {
                        TextField("订阅名称", text: $subName)
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                        TextField("M3U / M3U8 / TXT 订阅链接", text: $m3uUrl)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                        TextField("XMLTV EPG 节目单链接（选填）", text: $epgUrl)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                        Button {
                            isImporting = true
                            Task {
                                await vm.addIptv(name: subName, url: m3uUrl, epgUrl: epgUrl)
                                isImporting = false
                                showImport = false
                            }
                        } label: {
                            Text(isImporting ? "正在解析频道与多源聚合…" : "确认导入")
                                .font(.subheadline.bold())
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 11)
                                .background(LuminaPalette.accent, in: RoundedRectangle(cornerRadius: 12))
                                .foregroundStyle(.white)
                        }
                        .buttonStyle(.plain)
                        .disabled(isImporting || m3uUrl.count < 8)
                    }
                    .padding(16)
                    .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 16))
                    .padding(.horizontal, 20)
                }

                if !vm.liveTvState.groups.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 10) {
                            ForEach(["全部", "收藏"] + vm.liveTvState.groups, id: \.self) { grp in
                                Button {
                                    selectedGroup = grp
                                } label: {
                                    Text(grp)
                                        .font(.subheadline.weight(.semibold))
                                        .padding(.horizontal, 14)
                                        .padding(.vertical, 8)
                                        .background(
                                            selectedGroup == grp ? LuminaPalette.accent : LuminaPalette.surface,
                                            in: Capsule()
                                        )
                                        .foregroundStyle(.white)
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(.horizontal, 20)
                    }
                }

                ForEach(filteredChannels, id: \.id) { ch in
                    HStack(spacing: 14) {
                        Button {
                            vm.launchLiveChannel(ch)
                        } label: {
                            HStack(spacing: 14) {
                                RemoteArtworkImage(urlString: ch.logoUrl, contentMode: .fit)
                                    .frame(width: 54, height: 54)
                                    .clipShape(RoundedRectangle(cornerRadius: 10))
                                VStack(alignment: .leading, spacing: 4) {
                                    HStack(spacing: 6) {
                                        Text(ch.name)
                                            .font(.headline)
                                            .foregroundStyle(.white)
                                        if !ch.backupStreamUrls.isEmpty {
                                            BadgePill(text: "\(ch.backupStreamUrls.count + 1) 源")
                                        }
                                    }
                                    Text(ch.nowTitle.map { "正在播出：\($0)" } ?? ch.group)
                                        .font(.caption)
                                        .foregroundStyle(.white.opacity(0.68))
                                        .lineLimit(1)
                                }
                                Spacer()
                            }
                        }
                        .buttonStyle(.plain)

                        Button {
                            if let rt = vm.runtime {
                                vm.liveTvState = rt.toggleIptvFavorite(channelId: ch.id)
                            }
                        } label: {
                            Image(systemName: ch.isFavorite ? "star.fill" : "star")
                                .foregroundStyle(ch.isFavorite ? Color.yellow : Color.white.opacity(0.5))
                                .padding(8)
                        }
                        .buttonStyle(.plain)
                    }
                    .padding(12)
                    .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 14))
                    .padding(.horizontal, 20)
                }
            }
            .padding(.vertical, 16)
        }
        .background(LuminaPalette.canvasBg.ignoresSafeArea())
        .navigationTitle("电视直播 (\(vm.liveTvState.channels.count))")
    }
}

struct SettingsAndSyncView: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    @State private var showAddServer = false
    @State private var newRouteLabels: [String: String] = [:]
    @State private var newRouteUrls: [String: String] = [:]
    @State private var proxyMode = "system"
    @State private var customProxyUrl = "http://127.0.0.1:7897"
    @State private var tmdbApiKey = ""

    @State private var syncProvider = "webdav"
    @State private var syncEndpoint = ""
    @State private var syncUsername = ""
    @State private var syncGistId = ""
    @State private var syncToken = ""
    @State private var syncPassphrase = ""
    @State private var autoSyncOnStartup = true
    @State private var autoPushOnChange = true
    @State private var isSyncing = false

    // Dual-Engine, AFR, Online Subtitles & Scrobbling Preferences
    @State private var appleEngine = "auto"
    @State private var autoFrameRateMatch = true
    @State private var skipIntroMode = "button"
    @State private var opensubtitlesKey = ""
    @State private var assrtToken = ""
    @State private var traktEnabled = false
    @State private var traktClientId = ""
    @State private var traktToken = ""
    @State private var bangumiEnabled = false
    @State private var bangumiToken = ""

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                // Section 1: Multi-Server & Multi-Route Failover
                VStack(alignment: .leading, spacing: 12) {
                    HStack {
                        Text("媒体服务器与多线路测速")
                            .font(.title3.bold())
                        Spacer()
                        Button(showAddServer ? "收起" : "添加新服务器") {
                            showAddServer.toggle()
                        }
                        .font(.subheadline.bold())
                    }

                    if showAddServer {
                        ServerOnboardingCard()
                    }

                    ForEach(vm.servers, id: \.id) { srv in
                        VStack(alignment: .leading, spacing: 10) {
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text("\(srv.name) (\(srv.serverType.uppercased()))")
                                        .font(.headline)
                                    Text("\(srv.username) · \(srv.activeUrl)")
                                        .font(.caption)
                                        .foregroundStyle(.white.opacity(0.65))
                                }
                                Spacer()
                                if vm.activeServerId != srv.id {
                                    Button("切换至此服") {
                                        Task { await vm.switchServer(srv.id) }
                                    }
                                    .font(.caption.bold())
                                }
                                Button("并发测速") {
                                    Task { await vm.pingRoutes(serverId: srv.id) }
                                }
                                .font(.caption.bold())
                                Button("删除") {
                                    Task { await vm.removeServer(srv.id) }
                                }
                                .font(.caption.bold())
                                .foregroundStyle(.red)
                            }

                            ForEach(srv.routes, id: \.id) { route in
                                HStack {
                                    Image(systemName: srv.activeRouteId == route.id ? "checkmark.circle.fill" : "circle")
                                        .foregroundStyle(srv.activeRouteId == route.id ? LuminaPalette.accent : .gray)
                                    Text("\(route.label) · \(route.url)")
                                        .font(.caption)
                                    Spacer()
                                    if let ms = vm.routePings[route.id]?.latencyMs ?? route.lastPingMs {
                                        Text("\(ms) ms")
                                            .font(.caption2.bold())
                                            .foregroundStyle(.green)
                                    }
                                    if srv.activeRouteId != route.id {
                                        Button("启用") {
                                            Task { await vm.switchRoute(serverId: srv.id, routeId: route.id) }
                                        }
                                        .font(.caption2.bold())
                                    }
                                }
                            }

                            HStack(spacing: 8) {
                                TextField(
                                    "备用线路名",
                                    text: Binding(
                                        get: { newRouteLabels[srv.id] ?? "" },
                                        set: { newRouteLabels[srv.id] = $0 }
                                    )
                                )
                                .padding(8)
                                .background(Color.black.opacity(0.25), in: RoundedRectangle(cornerRadius: 8))
                                TextField(
                                    "https://backup.example.com",
                                    text: Binding(
                                        get: { newRouteUrls[srv.id] ?? "" },
                                        set: { newRouteUrls[srv.id] = $0 }
                                    )
                                )
                                .textInputAutocapitalization(.never)
                                .autocorrectionDisabled()
                                .padding(8)
                                .background(Color.black.opacity(0.25), in: RoundedRectangle(cornerRadius: 8))
                                Button("加线") {
                                    let lbl = newRouteLabels[srv.id] ?? ""
                                    let rurl = newRouteUrls[srv.id] ?? ""
                                    vm.addRoute(serverId: srv.id, label: lbl, url: rurl)
                                    newRouteLabels[srv.id] = ""
                                    newRouteUrls[srv.id] = ""
                                }
                                .font(.caption.bold())
                            }
                        }
                        .padding(14)
                        .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 16))
                    }
                }
                .padding(.horizontal, 20)

                // Section 1.5: Family & Parent Category Filtering ("家庭与长辈分类过滤")
                FamilyContentFilterAppleCard()
                    .padding(.horizontal, 20)

                // Section 1.8: Dual-Engine Playback (AVPlayer + MPVKit Metal), AFR & Scrobbling
                VStack(alignment: .leading, spacing: 12) {
                    Text("双播放引擎 (AVPlayer + MPVKit Metal)、帧率匹配与追剧打卡")
                        .font(.title3.bold())

                    Picker("Apple 播放内核策略", selection: $appleEngine) {
                        Text("智能双引擎（推荐：MP4 走 AVPlayer，MKV/ASS/PGS 走 MPV Metal）").tag("auto")
                        Text("强制 MPVKit Metal 硬解").tag("mpv")
                        Text("仅原生 AVPlayer").tag("avplayer")
                    }

                    Toggle("自动匹配影片原始帧率与 HDR / 杜比视界动态范围 (tvOS AFR)", isOn: $autoFrameRateMatch)

                    Picker("片头跳过策略", selection: $skipIntroMode) {
                        Text("弹出跳过按钮").tag("button")
                        Text("自动跳过片头").tag("auto")
                        Text("关闭").tag("off")
                    }
                    .pickerStyle(.segmented)

                    SecureField("OpenSubtitles API Key（在线搜字幕选填）", text: $opensubtitlesKey)
                        .padding(11)
                        .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                    SecureField("射手网 Assrt API Token（中文在线字幕选填）", text: $assrtToken)
                        .padding(11)
                        .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))

                    Toggle("播放完成 85% 自动同步进度至 Trakt.tv", isOn: $traktEnabled)
                    if traktEnabled {
                        TextField("Trakt Client ID", text: $traktClientId)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                        SecureField("Trakt OAuth Access Token（留空保持已保存凭证）", text: $traktToken)
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                    }

                    Toggle("播放完成 85% 自动在 Bangumi (番组计划) 点格子", isOn: $bangumiEnabled)
                    if bangumiEnabled {
                        SecureField("Bangumi Personal Access Token（留空保持已保存凭证）", text: $bangumiToken)
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                    }

                    Button {
                        vm.savePlayerPreferences(
                            FfiPlayerPreferencesUpdate(
                                uiLanguage: vm.playerPrefs.uiLanguage,
                                applePlayerEngine: appleEngine,
                                autoFrameRateMatch: autoFrameRateMatch,
                                skipIntroMode: skipIntroMode,
                                holdSpeedMultiplier: vm.playerPrefs.holdSpeedMultiplier,
                                traktEnabled: traktEnabled,
                                traktClientId: traktClientId.isEmpty ? nil : traktClientId,
                                traktAccessToken: traktToken.isEmpty ? nil : traktToken,
                                bangumiEnabled: bangumiEnabled,
                                bangumiAccessToken: bangumiToken.isEmpty ? nil : bangumiToken,
                                opensubtitlesApiKey: opensubtitlesKey.isEmpty ? nil : opensubtitlesKey,
                                assrtApiToken: assrtToken.isEmpty ? nil : assrtToken
                            )
                        )
                        traktToken = ""
                        bangumiToken = ""
                        opensubtitlesKey = ""
                        assrtToken = ""
                    } label: {
                        Text("保存播放内核、在线字幕与打卡配置")
                            .font(.subheadline.bold())
                            .padding(.horizontal, 18)
                            .padding(.vertical, 10)
                            .background(LuminaPalette.accent, in: Capsule())
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 20)

                // Section 2: E2E Encrypted Cloud Sync (ChaCha20-Poly1305)
                VStack(alignment: .leading, spacing: 12) {
                    Text("端到端加密全量云同步 (ChaCha20-Poly1305)")
                        .font(.title3.bold())
                    Text("与 Windows / macOS / Android / Android TV 客户端无缝互通媒体服务器、多线路、IPTV 直播源、WebDAV 挂载源与观看记录。")
                        .font(.caption)
                        .foregroundStyle(.white.opacity(0.68))

                    Picker("云端提供方", selection: $syncProvider) {
                        Text("WebDAV").tag("webdav")
                        Text("GitHub Gist").tag("gist")
                        Text("S3 / R2 预签名 URL").tag("s3_url")
                    }
                    .pickerStyle(.segmented)

                    if syncProvider != "gist" {
                        TextField("同步地址 Endpoint URL", text: $syncEndpoint)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                    } else {
                        TextField("Gist ID（首次上传可留空自动创建）", text: $syncGistId)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                    }

                    if syncProvider == "webdav" {
                        TextField("WebDAV 用户名", text: $syncUsername)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                    }

                    SecureField(syncProvider == "gist" ? "GitHub PAT Token" : "访问密码 / Secret Token", text: $syncToken)
                        .padding(11)
                        .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))

                    SecureField("端到端加密主口令 (Passphrase)", text: $syncPassphrase)
                        .padding(11)
                        .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))

                    Toggle("App 启动时静默拉取并合并云端快照", isOn: $autoSyncOnStartup)
                    Toggle("停止播放或新增存储源后自动静默防抖上云", isOn: $autoPushOnChange)

                    HStack(spacing: 12) {
                        Button {
                            saveSyncConfig()
                            isSyncing = true
                            Task {
                                await vm.syncPull()
                                isSyncing = false
                            }
                        } label: {
                            Label("从云端拉取并合并", systemImage: "icloud.and.arrow.down")
                                .font(.subheadline.bold())
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 12)
                                .background(LuminaPalette.accent, in: RoundedRectangle(cornerRadius: 12))
                                .foregroundStyle(.white)
                        }
                        .buttonStyle(.plain)
                        .disabled(isSyncing)

                        Button {
                            saveSyncConfig()
                            isSyncing = true
                            Task {
                                await vm.syncPush()
                                isSyncing = false
                            }
                        } label: {
                            Label("加密推送至云端", systemImage: "icloud.and.arrow.up")
                                .font(.subheadline.bold())
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 12)
                                .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 12))
                                .foregroundStyle(.white)
                        }
                        .buttonStyle(.plain)
                        .disabled(isSyncing)
                    }
                }
                .padding(.horizontal, 20)

                // Section 3: Network Proxy & TMDB Scraper Token
                VStack(alignment: .leading, spacing: 12) {
                    Text("网络代理 (HTTP / 纯 SOCKS5 桥接) 与 TMDB 刮削")
                        .font(.title3.bold())

                    Picker("代理模式", selection: $proxyMode) {
                        Text("跟随系统").tag("system")
                        Text("自定义 HTTP/SOCKS5").tag("custom")
                        Text("强制直连").tag("direct")
                    }
                    .pickerStyle(.segmented)

                    if proxyMode == "custom" {
                        TextField("如 http://192.168.1.2:7890 或 socks5://192.168.1.2:1080", text: $customProxyUrl)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .padding(11)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))
                    }

                    SecureField("TMDB API Key 或 Read Access Token（选填）", text: $tmdbApiKey)
                        .padding(11)
                        .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))

                    Button {
                        if let rt = vm.runtime {
                            vm.proxyStatus = rt.setProxyConfig(mode: proxyMode, customUrl: customProxyUrl)
                            if !tmdbApiKey.isEmpty {
                                rt.setTmdbApiKey(apiKey: tmdbApiKey)
                            }
                            vm.bannerMessage = "网络与刮削设置已保存（\(vm.proxyStatus.summaryLabel)）"
                        }
                    } label: {
                        Text("保存网络与刮削配置")
                            .font(.subheadline.bold())
                            .padding(.horizontal, 18)
                            .padding(.vertical, 10)
                            .background(LuminaPalette.accent, in: Capsule())
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 20)

                #if !os(tvOS)
                // Section 4: Offline Downloads Queue on iOS / iPadOS
                if !vm.downloads.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("离线下载队列 (\(vm.downloads.count))")
                            .font(.title3.bold())

                        ForEach(vm.downloads, id: \.id) { task in
                            HStack {
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(task.title).font(.subheadline.bold())
                                    let mbDone = Double(task.downloadedBytes) / 1_048_576.0
                                    let mbTotal = max(Double(task.totalBytes) / 1_048_576.0, 1.0)
                                    Text(String(format: "%@ · %.1f / %.1f MB", task.status, mbDone, mbTotal))
                                        .font(.caption)
                                        .foregroundStyle(.white.opacity(0.65))
                                }
                                Spacer()
                                if task.status == "downloading" {
                                    Button("暂停") {
                                        if let rt = vm.runtime {
                                            vm.downloads = rt.pauseDownload(taskId: task.id)
                                        }
                                    }
                                    .font(.caption.bold())
                                } else if task.status == "paused" || task.status == "failed" {
                                    Button("继续") {
                                        if let rt = vm.runtime {
                                            vm.downloads = rt.resumeDownload(taskId: task.id)
                                        }
                                    }
                                    .font(.caption.bold())
                                }
                                Button("删除") {
                                    if let rt = vm.runtime {
                                        vm.downloads = rt.deleteDownload(taskId: task.id)
                                    }
                                }
                                .font(.caption.bold())
                                .foregroundStyle(.red)
                            }
                            .padding(12)
                            .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 12))
                        }
                    }
                    .padding(.horizontal, 20)
                }
                #endif
            }
            .padding(.vertical, 16)
        }
        .background(LuminaPalette.canvasBg.ignoresSafeArea())
        .navigationTitle("设置与云同步")
        .onAppear {
            hydrateExistingSettings()
        }
    }

    private func saveSyncConfig() {
        guard let rt = vm.runtime else { return }
        rt.configureCloudSync(
            input: FfiSyncConfigInput(
                provider: syncProvider,
                endpoint: syncEndpoint,
                username: syncUsername.isEmpty ? nil : syncUsername,
                gistId: syncGistId.isEmpty ? nil : syncGistId,
                secretToken: syncToken.isEmpty ? nil : syncToken,
                passphrase: syncPassphrase.isEmpty ? nil : syncPassphrase,
                autoSyncOnStartup: autoSyncOnStartup,
                autoPushOnChange: autoPushOnChange
            )
        )
    }

    private func hydrateExistingSettings() {
        let prefs = vm.playerPrefs
        appleEngine = prefs.applePlayerEngine
        autoFrameRateMatch = prefs.autoFrameRateMatch
        skipIntroMode = prefs.skipIntroMode
        traktEnabled = prefs.traktEnabled
        traktClientId = prefs.traktClientId ?? ""
        bangumiEnabled = prefs.bangumiEnabled
        autoSyncOnStartup = prefs.autoSyncOnStartup
        autoPushOnChange = prefs.autoPushOnChange

        guard let rt = vm.runtime,
              let jsonStr = try? rt.getSettingsJson(),
              let data = jsonStr.data(using: .utf8),
              let obj = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
        else { return }

        proxyMode = (obj["proxyMode"] as? String) ?? "system"
        customProxyUrl = (obj["customProxyUrl"] as? String) ?? customProxyUrl
        tmdbApiKey = (obj["tmdbApiKey"] as? String) ?? ""

        if let cs = obj["cloudSync"] as? [String: Any] {
            syncProvider = (cs["provider"] as? String) ?? "webdav"
            syncEndpoint = (cs["endpoint"] as? String) ?? ""
            syncUsername = (cs["username"] as? String) ?? ""
            syncGistId = (cs["gistId"] as? String) ?? ""
            syncToken = (cs["secretToken"] as? String) ?? ""
            syncPassphrase = (cs["passphrase"] as? String) ?? ""
            autoSyncOnStartup = (cs["autoSyncOnStartup"] as? Bool) ?? true
            autoPushOnChange = (cs["autoPushOnChange"] as? Bool) ?? false
        }
    }
}

private let applePresetFilterTags = [
    "恐怖", "惊悚", "血腥", "成人", "情色", "动漫", "二次元", "购物", "测试",
]

struct FamilyContentFilterAppleCard: View {
    @EnvironmentObject private var vm: LuminaAppViewModel

    @State private var unlockedPin: String?
    @State private var pinAttempt = ""
    @State private var enabled = false
    @State private var defaultEnabledOnSync = false
    @State private var hideAdultContent = true
    @State private var hiddenLibraryIds: [String] = []
    @State private var hiddenIptvGroups: [String] = []
    @State private var hiddenSourceIds: [String] = []
    @State private var blockedCategories: [String] = []
    @State private var customTagInput = ""
    @State private var newPinInput = ""
    @State private var isSaving = false

    private var isLocked: Bool {
        vm.contentFilter.hasPin && unlockedPin == nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Label("家庭与长辈分类过滤（防误触与默认隐藏）", systemImage: "shield.lefthalf.filled")
                    .font(.title3.bold())
                Spacer()
                if vm.contentFilter.hasPin && unlockedPin != nil {
                    Button("重新锁定") {
                        unlockedPin = nil
                    }
                    .font(.caption.bold())
                }
            }

            if isLocked {
                Text("已启用家庭分类过滤管理密码。输入 4–8 位数字密码后方可查看或修改已隐藏的媒体库与分类标签。")
                    .font(.caption)
                    .foregroundStyle(.white.opacity(0.7))

                HStack(spacing: 10) {
                    SecureField("输入 4-8 位数字密码", text: $pinAttempt)
                        .padding(11)
                        .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 10))

                    Button("解锁") {
                        let clean = pinAttempt.trimmingCharacters(in: .whitespacesAndNewlines)
                        if vm.verifyFilterPin(clean) {
                            unlockedPin = clean
                            pinAttempt = ""
                            Task { await vm.loadFilterCatalog() }
                        } else {
                            vm.errorMessage = "分类过滤管理密码错误"
                        }
                    }
                    .font(.subheadline.bold())
                    .padding(.horizontal, 18)
                    .padding(.vertical, 11)
                    .background(LuminaPalette.accent, in: RoundedRectangle(cornerRadius: 10))
                    .foregroundStyle(.white)
                    .buttonStyle(.plain)
                }
            } else {
                VStack(alignment: .leading, spacing: 12) {
                    Toggle("在本机启用分类与媒体库过滤", isOn: $enabled)
                    Toggle("自动屏蔽 18+ / 成人分级与敏感标签", isOn: $hideAdultContent)
                    Toggle("云同步至新设备（如客厅 Apple TV）时默认开启过滤", isOn: $defaultEnabledOnSync)

                    if !vm.filterCatalog.libraries.isEmpty {
                        Text("点击隐藏指定的媒体库（红色代表对家人隐藏）：")
                            .font(.caption.bold())
                            .foregroundStyle(.white.opacity(0.78))
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 8) {
                                ForEach(vm.filterCatalog.libraries, id: \.id) { lib in
                                    let hidden = hiddenLibraryIds.contains(lib.id)
                                    Button {
                                        toggleValue(&hiddenLibraryIds, lib.id)
                                    } label: {
                                        Label(
                                            hidden ? "\(lib.name) · 已隐藏" : lib.name,
                                            systemImage: hidden ? "eye.slash.fill" : "eye"
                                        )
                                        .font(.caption.bold())
                                        .padding(.horizontal, 12)
                                        .padding(.vertical, 8)
                                        .background(
                                            hidden ? Color.red.opacity(0.32) : Color.white.opacity(0.08),
                                            in: Capsule()
                                        )
                                        .foregroundStyle(.white)
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }
                    }

                    if !vm.filterCatalog.iptvGroups.isEmpty {
                        Text("点击隐藏指定的电视直播分组：")
                            .font(.caption.bold())
                            .foregroundStyle(.white.opacity(0.78))
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 8) {
                                ForEach(vm.filterCatalog.iptvGroups, id: \.self) { grp in
                                    let hidden = hiddenIptvGroups.contains(grp)
                                    Button {
                                        toggleValue(&hiddenIptvGroups, grp)
                                    } label: {
                                        Text(hidden ? "已隐藏 · \(grp)" : grp)
                                            .font(.caption.bold())
                                            .padding(.horizontal, 12)
                                            .padding(.vertical, 8)
                                            .background(
                                                hidden ? Color.red.opacity(0.32) : Color.white.opacity(0.08),
                                                in: Capsule()
                                            )
                                            .foregroundStyle(.white)
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }
                    }

                    if !vm.filterCatalog.externalSources.isEmpty {
                        Text("点击隐藏指定的 WebDAV 存储源：")
                            .font(.caption.bold())
                            .foregroundStyle(.white.opacity(0.78))
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 8) {
                                ForEach(vm.filterCatalog.externalSources, id: \.id) { src in
                                    let hidden = hiddenSourceIds.contains(src.id)
                                    Button {
                                        toggleValue(&hiddenSourceIds, src.id)
                                    } label: {
                                        Text(hidden ? "已隐藏 · \(src.name)" : src.name)
                                            .font(.caption.bold())
                                            .padding(.horizontal, 12)
                                            .padding(.vertical, 8)
                                            .background(
                                                hidden ? Color.red.opacity(0.32) : Color.white.opacity(0.08),
                                                in: Capsule()
                                            )
                                            .foregroundStyle(.white)
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }
                    }

                    Text("按流派 / 分类标签屏蔽：")
                        .font(.caption.bold())
                        .foregroundStyle(.white.opacity(0.78))

                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(applePresetFilterTags, id: \.self) { tag in
                                let active = blockedCategories.contains { $0.caseInsensitiveCompare(tag) == .orderedSame }
                                Button {
                                    if active {
                                        blockedCategories.removeAll { $0.caseInsensitiveCompare(tag) == .orderedSame }
                                    } else {
                                        blockedCategories.append(tag)
                                    }
                                } label: {
                                    Text(active ? "已屏蔽 · \(tag)" : "+ \(tag)")
                                        .font(.caption.bold())
                                        .padding(.horizontal, 12)
                                        .padding(.vertical, 8)
                                        .background(
                                            active ? Color.red.opacity(0.32) : Color.white.opacity(0.08),
                                            in: Capsule()
                                        )
                                        .foregroundStyle(.white)
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }

                    HStack(spacing: 8) {
                        TextField("添加自定义屏蔽分类词条", text: $customTagInput)
                            .padding(10)
                            .background(Color.black.opacity(0.28), in: RoundedRectangle(cornerRadius: 10))
                        Button("添加") {
                            let clean = customTagInput.trimmingCharacters(in: .whitespacesAndNewlines)
                            if !clean.isEmpty && !blockedCategories.contains(where: { $0.caseInsensitiveCompare(clean) == .orderedSame }) {
                                blockedCategories.append(clean)
                            }
                            customTagInput = ""
                        }
                        .font(.caption.bold())
                    }

                    HStack(spacing: 8) {
                        SecureField(
                            vm.contentFilter.hasPin ? "修改 4-8 位数字密码（留空保持不变）" : "设置 4-8 位数字管理密码（选填，推荐）",
                            text: $newPinInput
                        )
                        .padding(10)
                        .background(Color.black.opacity(0.28), in: RoundedRectangle(cornerRadius: 10))

                        if vm.contentFilter.hasPin {
                            Button("清除密码") {
                                Task { await persistFilter(clearPin: true) }
                            }
                            .font(.caption.bold())
                            .foregroundStyle(.red)
                        }
                    }

                    Button {
                        Task { await persistFilter(clearPin: false) }
                    } label: {
                        Text(isSaving ? "正在保存并刷新海报墙…" : "保存家庭分类过滤并立即生效")
                            .font(.subheadline.bold())
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 12)
                            .background(LuminaPalette.accent, in: RoundedRectangle(cornerRadius: 12))
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)
                    .disabled(isSaving)
                }
                .padding(16)
                .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 16))
            }
        }
        .onAppear {
            syncFromViewModel()
            if !isLocked {
                Task { await vm.loadFilterCatalog() }
            }
        }
        .onChange(of: vm.contentFilter.enabled) { _, _ in
            syncFromViewModel()
        }
    }

    private func syncFromViewModel() {
        let cf = vm.contentFilter
        enabled = cf.enabled
        defaultEnabledOnSync = cf.defaultEnabledOnSync
        hideAdultContent = cf.hideAdultContent
        hiddenLibraryIds = cf.hiddenLibraryIds
        hiddenIptvGroups = cf.hiddenIptvGroups
        hiddenSourceIds = cf.hiddenSourceIds
        blockedCategories = cf.blockedCategories
    }

    private func toggleValue(_ list: inout [String], _ value: String) {
        if let idx = list.firstIndex(of: value) {
            list.remove(at: idx)
        } else {
            list.append(value)
        }
    }

    private func persistFilter(clearPin: Bool) async {
        isSaving = true
        defer { isSaving = false }
        let trimmedNewPin = newPinInput.trimmingCharacters(in: .whitespacesAndNewlines)
        let ok = await vm.saveContentFilter(
            FfiContentFilterUpdate(
                enabled: enabled,
                defaultEnabledOnSync: defaultEnabledOnSync,
                hideAdultContent: hideAdultContent,
                hiddenLibraryIds: hiddenLibraryIds,
                hiddenIptvGroups: hiddenIptvGroups,
                hiddenSourceIds: hiddenSourceIds,
                blockedCategories: blockedCategories,
                currentPin: unlockedPin,
                newPin: clearPin || trimmedNewPin.isEmpty ? nil : trimmedNewPin,
                clearPin: clearPin
            )
        )
        if ok {
            if clearPin {
                unlockedPin = nil
                newPinInput = ""
            } else if !trimmedNewPin.isEmpty {
                unlockedPin = trimmedNewPin
                newPinInput = ""
            }
        }
    }
}
