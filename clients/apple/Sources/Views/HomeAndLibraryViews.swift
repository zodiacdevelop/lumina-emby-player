import SwiftUI

struct HomeDashboardView: View {
    @EnvironmentObject private var vm: LuminaAppViewModel

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) {
                if vm.servers.isEmpty {
                    ServerOnboardingCard()
                        .padding(.horizontal, 20)
                        .padding(.top, 20)
                } else if let dash = vm.dashboard {
                    if let hero = dash.heroItems.first {
                        HeroSpotlightCard(card: hero)
                            .padding(.horizontal, 20)
                    }

                    ForEach(dash.sections, id: \.id) { section in
                        VStack(alignment: .leading, spacing: 14) {
                            Text(section.title)
                                .font(.title3.bold())
                                .foregroundStyle(.white)
                                .padding(.horizontal, 20)

                            ScrollView(.horizontal, showsIndicators: false) {
                                LazyHStack(spacing: 16) {
                                    ForEach(section.items, id: \.id) { item in
                                        NavigationLink {
                                            MediaDetailView(serverId: item.serverId, itemId: item.id, initialCard: item)
                                        } label: {
                                            if section.cardShape == "backdrop" {
                                                MediaBackdropCard(card: item)
                                            } else {
                                                MediaPosterCard(card: item)
                                            }
                                        }
                                        .buttonStyle(.plain)
                                    }
                                }
                                .padding(.horizontal, 20)
                            }
                        }
                    }
                } else if vm.isLoadingDashboard {
                    ProgressView("正在同步海报墙与续播记录…")
                        .frame(maxWidth: .infinity, minHeight: 320)
                }
            }
            .padding(.bottom, 40)
        }
        .background(LuminaPalette.canvasBg.ignoresSafeArea())
        .navigationTitle(activeServerTitle)
        .toolbar {
            if !vm.servers.isEmpty {
                ToolbarItem(placement: .primaryAction) {
                    Button {
                        Task { await vm.loadHomeDashboard() }
                    } label: {
                        Image(systemName: "arrow.clockwise")
                    }
                }
            }
        }
    }

    private var activeServerTitle: String {
        if let sid = vm.activeServerId, let srv = vm.servers.first(where: { $0.id == sid }) {
            return "Lumina · \(srv.name)"
        }
        return "Lumina"
    }
}

struct HeroSpotlightCard: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    let card: FfiMediaCard

    private var heroHeight: CGFloat {
        #if os(tvOS)
        return 460
        #else
        return 300
        #endif
    }

    var body: some View {
        ZStack(alignment: .bottomLeading) {
            RemoteArtworkImage(urlString: card.backdropUrl ?? card.posterUrl)
                .frame(maxWidth: .infinity)
                .frame(height: heroHeight)
                .clipShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
                .overlay(
                    LinearGradient(
                        colors: [.clear, .black.opacity(0.45), .black.opacity(0.88)],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 24, style: .continuous))
                )

            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 6) {
                    ForEach(card.badges, id: \.self) { b in
                        BadgePill(text: b)
                    }
                    if let y = card.year {
                        Text(String(y))
                            .font(.caption.bold())
                            .foregroundStyle(.white.opacity(0.8))
                    }
                }

                Text(card.name)
                    .font(.largeTitle.bold())
                    .foregroundStyle(.white)
                    .lineLimit(2)

                if let overview = card.overview, !overview.isEmpty {
                    Text(overview)
                        .font(.callout)
                        .foregroundStyle(.white.opacity(0.78))
                        .lineLimit(2)
                }

                HStack(spacing: 14) {
                    if card.itemType != "Series" {
                        Button {
                            Task {
                                await vm.launchEmbyPlayback(
                                    serverId: card.serverId,
                                    itemId: card.id,
                                    resumePosition: true
                                )
                            }
                        } label: {
                            Label(card.positionSec > 15 ? "继续播放" : "立即直连播放", systemImage: "play.fill")
                                .font(.callout.bold())
                                .padding(.horizontal, 18)
                                .padding(.vertical, 10)
                                .background(LuminaPalette.accent, in: Capsule())
                                .foregroundStyle(.white)
                        }
                        .buttonStyle(.plain)
                    }

                    NavigationLink {
                        MediaDetailView(serverId: card.serverId, itemId: card.id, initialCard: card)
                    } label: {
                        Label("详情与片源", systemImage: "info.circle")
                            .font(.callout.weight(.semibold))
                            .padding(.horizontal, 16)
                            .padding(.vertical, 10)
                            .background(.ultraThinMaterial, in: Capsule())
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)
                }
                .padding(.top, 4)
            }
            .padding(24)
        }
    }
}

struct ServerOnboardingCard: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    @State private var name = ""
    @State private var url = "https://"
    @State private var serverType = "auto"
    @State private var username = ""
    @State private var password = ""
    @State private var preset = "infuse"
    @State private var isSubmitting = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Label("连接 Emby / Jellyfin 媒体服务器", systemImage: "server.rack")
                .font(.title2.bold())
                .foregroundStyle(.white)

            Text("原生支持 100% 免转码直连、302 网盘重定向流中继、Apple VideoToolbox 硬件 HDR / 杜比视界输出与跨设备加密云同步。")
                .font(.subheadline)
                .foregroundStyle(.white.opacity(0.7))

            VStack(spacing: 12) {
                TextField("服务器备注（选填）", text: $name)
                    .padding(12)
                    .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 12))

                TextField("服务器地址（如 https://emby.example.com:8920）", text: $url)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .padding(12)
                    .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 12))

                TextField("用户名", text: $username)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .padding(12)
                    .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 12))

                SecureField("密码", text: $password)
                    .padding(12)
                    .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 12))

                Picker("客户端标识兼容预设", selection: $preset) {
                    Text("Infuse Direct（推荐过白名单）").tag("infuse")
                    Text("Lumina Native").tag("lumina")
                    Text("Hills").tag("hills")
                }
                .pickerStyle(.segmented)
            }

            Button {
                isSubmitting = true
                Task {
                    await vm.loginServer(
                        name: name,
                        url: url,
                        serverType: serverType,
                        username: username,
                        password: password,
                        preset: preset
                    )
                    isSubmitting = false
                }
            } label: {
                HStack {
                    if isSubmitting {
                        ProgressView().tint(.white)
                    }
                    Text(isSubmitting ? "正在验证并加密保存凭证…" : "连接并进入海报墙")
                        .font(.headline)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 13)
                .background(LuminaPalette.accent, in: RoundedRectangle(cornerRadius: 14))
                .foregroundStyle(.white)
            }
            .buttonStyle(.plain)
            .disabled(isSubmitting || url.trimmingCharacters(in: .whitespaces).count < 8 || username.isEmpty)
        }
        .padding(24)
        .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 22, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 22, style: .continuous)
                .strokeBorder(LuminaPalette.surfaceBorder, lineWidth: 1)
        )
    }
}

struct LibraryBrowserView: View {
    @EnvironmentObject private var vm: LuminaAppViewModel

    private let azIndexLetters = [
        "#", "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M",
        "N", "O", "P", "Q", "R", "S", "T", "U", "V", "W", "X", "Y", "Z",
    ]

    private var gridColumns: [GridItem] {
        #if os(tvOS)
        return [GridItem(.adaptive(minimum: 230, maximum: 260), spacing: 28)]
        #else
        return [GridItem(.adaptive(minimum: 146, maximum: 180), spacing: 16)]
        #endif
    }

    private var hasActiveFilters: Bool {
        vm.filterGenre != nil
            || vm.filterYears != nil
            || vm.filterResolution != nil
            || vm.filterVideoRange != nil
            || vm.filterNameStartsWith != nil
            || vm.filterUnplayedOnly
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                if let libs = vm.dashboard?.libraries, !libs.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 10) {
                            ForEach(libs, id: \.id) { lib in
                                let active = vm.selectedLibraryId == lib.id
                                Button {
                                    Task {
                                        await vm.loadLibraryItems(libraryId: lib.id)
                                    }
                                } label: {
                                    Text(lib.name)
                                        .font(.subheadline.weight(.semibold))
                                        .padding(.horizontal, 16)
                                        .padding(.vertical, 9)
                                        .background(
                                            active ? LuminaPalette.accent : LuminaPalette.surface,
                                            in: Capsule()
                                        )
                                        .foregroundStyle(.white)
                                }
                                .buttonStyle(.plain)
                            }

                            Button {
                                vm.filterFavoritesOnly.toggle()
                                Task {
                                    await vm.loadLibraryItems(libraryId: vm.selectedLibraryId)
                                }
                            } label: {
                                Label("收藏", systemImage: vm.filterFavoritesOnly ? "heart.fill" : "heart")
                                    .font(.subheadline.weight(.semibold))
                                    .padding(.horizontal, 14)
                                    .padding(.vertical, 9)
                                    .background(
                                        vm.filterFavoritesOnly ? Color.pink.opacity(0.8) : LuminaPalette.surface,
                                        in: Capsule()
                                    )
                                    .foregroundStyle(.white)
                            }
                            .buttonStyle(.plain)

                            Button {
                                vm.filterUnplayedOnly.toggle()
                                Task {
                                    await vm.loadLibraryItems(libraryId: vm.selectedLibraryId)
                                }
                            } label: {
                                Text("仅未看")
                                    .font(.subheadline.weight(.semibold))
                                    .padding(.horizontal, 14)
                                    .padding(.vertical, 9)
                                    .background(
                                        vm.filterUnplayedOnly ? LuminaPalette.accent : LuminaPalette.surface,
                                        in: Capsule()
                                    )
                                    .foregroundStyle(.white)
                            }
                            .buttonStyle(.plain)
                        }
                        .padding(.horizontal, 20)
                    }
                }

                // Multi-Dimensional Resolution / Dynamic Range / Year / Genre Strip
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach([("4k", "4K UHD"), ("1080p", "1080P")], id: \.0) { code, label in
                            let active = vm.filterResolution == code
                            Button {
                                vm.filterResolution = active ? nil : code
                                Task { await vm.loadLibraryItems(libraryId: vm.selectedLibraryId) }
                            } label: {
                                Text(label)
                                    .font(.caption.bold())
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 7)
                                    .background(active ? LuminaPalette.accent : LuminaPalette.surface, in: Capsule())
                                    .foregroundStyle(.white)
                            }
                            .buttonStyle(.plain)
                        }

                        ForEach([("dovi", "Dolby Vision"), ("hdr", "HDR")], id: \.0) { code, label in
                            let active = vm.filterVideoRange == code
                            Button {
                                vm.filterVideoRange = active ? nil : code
                                Task { await vm.loadLibraryItems(libraryId: vm.selectedLibraryId) }
                            } label: {
                                Text(label)
                                    .font(.caption.bold())
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 7)
                                    .background(active ? LuminaPalette.accent : LuminaPalette.surface, in: Capsule())
                                    .foregroundStyle(.white)
                            }
                            .buttonStyle(.plain)
                        }

                        ForEach([("2026", "2026"), ("2025", "2025"), ("2024", "2024"), ("2020,2021,2022,2023", "2020-23")], id: \.0) { yrs, label in
                            let active = vm.filterYears == yrs
                            Button {
                                vm.filterYears = active ? nil : yrs
                                Task { await vm.loadLibraryItems(libraryId: vm.selectedLibraryId) }
                            } label: {
                                Text(label)
                                    .font(.caption.bold())
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 7)
                                    .background(active ? LuminaPalette.accent : LuminaPalette.surface, in: Capsule())
                                    .foregroundStyle(.white)
                            }
                            .buttonStyle(.plain)
                        }

                        ForEach(vm.libraryGenres.prefix(14), id: \.self) { genre in
                            let active = vm.filterGenre == genre
                            Button {
                                vm.filterGenre = active ? nil : genre
                                Task { await vm.loadLibraryItems(libraryId: vm.selectedLibraryId) }
                            } label: {
                                Text(genre)
                                    .font(.caption.bold())
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 7)
                                    .background(active ? LuminaPalette.accent : LuminaPalette.surface, in: Capsule())
                                    .foregroundStyle(.white)
                            }
                            .buttonStyle(.plain)
                        }

                        if hasActiveFilters {
                            Button {
                                Task { await vm.resetLibraryFilters() }
                            } label: {
                                Label("重置", systemImage: "arrow.counterclockwise")
                                    .font(.caption.bold())
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 7)
                                    .background(Color.white.opacity(0.16), in: Capsule())
                                    .foregroundStyle(.white)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.horizontal, 20)
                }

                // A-Z Quick Jump Index Strip (Touch & Siri Remote Friendly)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(azIndexLetters, id: \.self) { ch in
                            let active = vm.filterNameStartsWith == ch
                            Button {
                                vm.filterNameStartsWith = active ? nil : ch
                                Task { await vm.loadLibraryItems(libraryId: vm.selectedLibraryId) }
                            } label: {
                                Text(ch)
                                    .font(.caption2.bold())
                                    .frame(width: 28, height: 28)
                                    .background(
                                        active ? Color.white : Color.white.opacity(0.06),
                                        in: Circle()
                                    )
                                    .foregroundStyle(active ? Color.black : Color.white.opacity(0.78))
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.horizontal, 20)
                }

                if vm.isLoadingLibrary {
                    ProgressView("正在加载媒体库…")
                        .frame(maxWidth: .infinity, minHeight: 260)
                } else if vm.libraryItems.isEmpty {
                    Text("当前分类暂无影片，请先在首页或设置中连接媒体服务器。")
                        .foregroundStyle(.white.opacity(0.6))
                        .frame(maxWidth: .infinity, minHeight: 240)
                } else {
                    LazyVGrid(columns: gridColumns, spacing: 22) {
                        ForEach(vm.libraryItems, id: \.id) { item in
                            NavigationLink {
                                MediaDetailView(serverId: item.serverId, itemId: item.id, initialCard: item)
                            } label: {
                                MediaPosterCard(card: item)
                            }
                            .buttonStyle(.plain)
                            .onAppear {
                                if item.id == vm.libraryItems.last?.id {
                                    Task { await vm.loadMoreLibraryItems() }
                                }
                            }
                        }
                    }
                    .padding(.horizontal, 20)

                    if vm.isLoadingMoreLibrary {
                        ProgressView("正在加载更多影片…")
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 16)
                    }
                }
            }
            .padding(.vertical, 16)
        }
        .background(LuminaPalette.canvasBg.ignoresSafeArea())
        .navigationTitle("媒体库 (\(vm.libraryTotalCount))")
    }
}

struct GlobalSearchView: View {
    @EnvironmentObject private var vm: LuminaAppViewModel

    private var gridColumns: [GridItem] {
        #if os(tvOS)
        return [GridItem(.adaptive(minimum: 230, maximum: 260), spacing: 28)]
        #else
        return [GridItem(.adaptive(minimum: 146, maximum: 180), spacing: 16)]
        #endif
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                HStack(spacing: 12) {
                    TextField("跨所有 Emby / Jellyfin 服务器与 WebDAV 聚合搜索…", text: $vm.searchKeyword)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .padding(12)
                        .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 14))
                        .onSubmit {
                            Task { await vm.performGlobalSearch() }
                        }

                    Button {
                        Task { await vm.performGlobalSearch() }
                    } label: {
                        Text("搜索")
                            .font(.subheadline.bold())
                            .padding(.horizontal, 18)
                            .padding(.vertical, 12)
                            .background(LuminaPalette.accent, in: RoundedRectangle(cornerRadius: 14))
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 20)

                if vm.isSearching {
                    ProgressView("正在并发检索所有媒体源…")
                        .frame(maxWidth: .infinity, minHeight: 200)
                } else if let res = vm.searchResults {
                    if !res.serverItems.isEmpty {
                        Text("媒体服务器结果 (\(res.serverItems.count))")
                            .font(.headline)
                            .padding(.horizontal, 20)

                        LazyVGrid(columns: gridColumns, spacing: 20) {
                            ForEach(res.serverItems, id: \.id) { item in
                                NavigationLink {
                                    MediaDetailView(serverId: item.serverId, itemId: item.id, initialCard: item)
                                } label: {
                                    MediaPosterCard(card: item)
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(.horizontal, 20)
                    }

                    if !res.externalGroups.isEmpty {
                        Text("WebDAV 外部挂载源结果 (\(res.externalGroups.count))")
                            .font(.headline)
                            .padding(.horizontal, 20)

                        ForEach(res.externalGroups, id: \.id) { group in
                            Button {
                                Task {
                                    await vm.launchExternalPlayback(group: group, episode: group.episodes.first)
                                }
                            } label: {
                                HStack(spacing: 14) {
                                    RemoteArtworkImage(urlString: group.posterUrl)
                                        .frame(width: 64, height: 96)
                                        .clipShape(RoundedRectangle(cornerRadius: 10))
                                    VStack(alignment: .leading, spacing: 6) {
                                        Text(group.title)
                                            .font(.headline)
                                            .foregroundStyle(.white)
                                        Text("\(group.sourceName) · 共 \(group.episodes.count) 个视频条目")
                                            .font(.caption)
                                            .foregroundStyle(.white.opacity(0.65))
                                    }
                                    Spacer()
                                    Image(systemName: "play.circle.fill")
                                        .font(.title2)
                                        .foregroundStyle(LuminaPalette.accent)
                                }
                                .padding(12)
                                .background(LuminaPalette.surface, in: RoundedRectangle(cornerRadius: 14))
                            }
                            .buttonStyle(.plain)
                            .padding(.horizontal, 20)
                        }
                    }

                    if res.serverItems.isEmpty && res.externalGroups.isEmpty {
                        Text("未找到匹配的影视内容")
                            .foregroundStyle(.white.opacity(0.6))
                            .frame(maxWidth: .infinity, minHeight: 180)
                    }
                }
            }
            .padding(.vertical, 16)
        }
        .background(LuminaPalette.canvasBg.ignoresSafeArea())
        .navigationTitle("聚合搜索")
    }
}
