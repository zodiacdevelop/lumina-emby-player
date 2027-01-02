import SwiftUI

struct MediaDetailView: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    let serverId: String
    let itemId: String
    let initialCard: FfiMediaCard?

    @State private var detail: FfiMediaDetail?
    @State private var seasonsBundle: FfiSeasonsAndEpisodes?
    @State private var collectionItems: [FfiMediaCard] = []
    @State private var selectedVersionId: String?
    @State private var isFavorite = false
    @State private var isPlayed = false
    @State private var isLoading = true
    @State private var showSkipRuleSheet = false

    private var gridColumns: [GridItem] {
        #if os(tvOS)
        return [GridItem(.adaptive(minimum: 220, maximum: 250), spacing: 26)]
        #else
        return [GridItem(.adaptive(minimum: 142, maximum: 176), spacing: 16)]
        #endif
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                let card = detail?.card ?? initialCard
                if let card {
                    ZStack(alignment: .bottomLeading) {
                        RemoteArtworkImage(urlString: card.backdropUrl ?? card.posterUrl)
                            .frame(maxWidth: .infinity)
                            .frame(height: headerHeight)
                            .overlay(
                                LinearGradient(
                                    colors: [.clear, LuminaPalette.canvasBg.opacity(0.65), LuminaPalette.canvasBg],
                                    startPoint: .top,
                                    endPoint: .bottom
                                )
                            )

                        VStack(alignment: .leading, spacing: 10) {
                            HStack(spacing: 6) {
                                ForEach(card.badges, id: \.self) { b in
                                    BadgePill(text: b)
                                }
                                if let rating = detail?.officialRating {
                                    BadgePill(text: rating)
                                }
                            }

                            Text(card.name)
                                .font(.largeTitle.bold())
                                .foregroundStyle(.white)

                            HStack(spacing: 12) {
                                if let y = card.year {
                                    Text(String(y))
                                }
                                if let score = card.rating, score > 0 {
                                    Label(String(format: "%.1f", score), systemImage: "star.fill")
                                        .foregroundStyle(.yellow)
                                }
                                if card.durationSec > 60 {
                                    Text("\(Int(card.durationSec / 60)) 分钟")
                                }
                                if let genres = detail?.genres, !genres.isEmpty {
                                    Text(genres.prefix(3).joined(separator: " · "))
                                }
                            }
                            .font(.subheadline)
                            .foregroundStyle(.white.opacity(0.75))
                        }
                        .padding(.horizontal, 24)
                        .padding(.bottom, 12)
                    }

                    // Action Buttons Row
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 12) {
                            if card.itemType != "Series" && card.itemType != "BoxSet" {
                                Button {
                                    Task {
                                        await vm.launchEmbyPlayback(
                                            serverId: serverId,
                                            itemId: itemId,
                                            mediaSourceId: selectedVersionId,
                                            resumePosition: true,
                                            seasonNumber: card.seasonNumber,
                                            episodeNumber: card.episodeNumber
                                        )
                                    }
                                } label: {
                                    Label(
                                        card.positionSec > 15 ? "续播 (\(formatDuration(card.positionSec)))" : "免转码直连播放",
                                        systemImage: "play.fill"
                                    )
                                    .font(.callout.bold())
                                    .padding(.horizontal, 20)
                                    .padding(.vertical, 12)
                                    .background(LuminaPalette.accent, in: Capsule())
                                    .foregroundStyle(.white)
                                }
                                .buttonStyle(.plain)

                                if card.positionSec > 15 {
                                    Button {
                                        Task {
                                            await vm.launchEmbyPlayback(
                                                serverId: serverId,
                                                itemId: itemId,
                                                mediaSourceId: selectedVersionId,
                                                resumePosition: false,
                                                seasonNumber: card.seasonNumber,
                                                episodeNumber: card.episodeNumber
                                            )
                                        }
                                    } label: {
                                        Label("从头播放", systemImage: "gobackward")
                                            .font(.callout.weight(.semibold))
                                            .padding(.horizontal, 16)
                                            .padding(.vertical, 12)
                                            .background(LuminaPalette.surface, in: Capsule())
                                            .foregroundStyle(.white)
                                    }
                                    .buttonStyle(.plain)
                                }

                                #if !os(tvOS)
                                Button {
                                    Task {
                                        await vm.enqueueOfflineDownload(
                                            serverId: serverId,
                                            itemId: itemId,
                                            mediaSourceId: selectedVersionId
                                        )
                                    }
                                } label: {
                                    Label("离线缓存", systemImage: "arrow.down.circle")
                                        .font(.callout.weight(.semibold))
                                        .padding(.horizontal, 16)
                                        .padding(.vertical, 12)
                                        .background(LuminaPalette.surface, in: Capsule())
                                            .foregroundStyle(.white)
                                }
                                .buttonStyle(.plain)
                                #endif
                            } else if card.itemType == "Series", let targetEp = preferredSeriesEpisode {
                                Button {
                                    Task {
                                        await vm.launchEmbyPlayback(
                                            serverId: serverId,
                                            itemId: targetEp.id,
                                            resumePosition: true,
                                            seasonNumber: targetEp.seasonNumber,
                                            episodeNumber: targetEp.episodeNumber,
                                            preloadedEpisodes: seasonsBundle?.episodes ?? []
                                        )
                                    }
                                } label: {
                                    let epNum = targetEp.episodeNumber ?? 1
                                    let ctaLabel = targetEp.positionSec > 15
                                        ? "续播第 \(epNum) 集 (\(formatDuration(targetEp.positionSec)))"
                                        : "播放第 \(epNum) 集"
                                    Label(ctaLabel, systemImage: "play.fill")
                                        .font(.callout.bold())
                                        .padding(.horizontal, 20)
                                        .padding(.vertical, 12)
                                        .background(LuminaPalette.accent, in: Capsule())
                                        .foregroundStyle(.white)
                                }
                                .buttonStyle(.plain)

                                Button {
                                    showSkipRuleSheet = true
                                } label: {
                                    Label("片头片尾规则", systemImage: "scissors")
                                        .font(.callout.weight(.semibold))
                                        .padding(.horizontal, 16)
                                        .padding(.vertical, 12)
                                        .background(LuminaPalette.surface, in: Capsule())
                                        .foregroundStyle(.white)
                                }
                                .buttonStyle(.plain)
                            }

                            Button {
                                Task { await toggleFavorite() }
                            } label: {
                                Label(isFavorite ? "已收藏" : "收藏", systemImage: isFavorite ? "heart.fill" : "heart")
                                    .font(.callout.weight(.semibold))
                                    .padding(.horizontal, 16)
                                    .padding(.vertical, 12)
                                    .background(LuminaPalette.surface, in: Capsule())
                                    .foregroundStyle(isFavorite ? Color.pink : Color.white)
                            }
                            .buttonStyle(.plain)

                            if card.itemType != "BoxSet" {
                                Button {
                                    Task { await togglePlayed() }
                                } label: {
                                    Label(isPlayed ? "已看" : "标为已看", systemImage: isPlayed ? "checkmark.circle.fill" : "circle")
                                        .font(.callout.weight(.semibold))
                                        .padding(.horizontal, 16)
                                        .padding(.vertical, 12)
                                        .background(LuminaPalette.surface, in: Capsule())
                                        .foregroundStyle(isPlayed ? Color.green : Color.white)
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(.horizontal, 24)
                    }

                    // Multi-version MediaSource Selector (e.g. 4K DoVi vs 1080p)
                    if let versions = detail?.versions, versions.count > 1 {
                        VStack(alignment: .leading, spacing: 10) {
                            Text("多版本片源切换")
                                .font(.headline)
                            ScrollView(.horizontal, showsIndicators: false) {
                                HStack(spacing: 10) {
                                    ForEach(versions, id: \.id) { ver in
                                        let active = selectedVersionId == ver.id
                                        Button {
                                            selectedVersionId = ver.id
                                        } label: {
                                            Text(ver.label)
                                                .font(.subheadline.weight(.semibold))
                                                .padding(.horizontal, 14)
                                                .padding(.vertical, 8)
                                                .background(
                                                    active ? LuminaPalette.accent : LuminaPalette.surface,
                                                    in: RoundedRectangle(cornerRadius: 10)
                                                )
                                                .foregroundStyle(.white)
                                        }
                                        .buttonStyle(.plain)
                                    }
                                }
                            }
                        }
                        .padding(.horizontal, 24)
                    }

                    if let overview = card.overview, !overview.isEmpty {
                        Text(overview)
                            .font(.body)
                            .foregroundStyle(.white.opacity(0.84))
                            .lineSpacing(4)
                            .padding(.horizontal, 24)
                    }

                    // BoxSet Collection Items Grid
                    if !collectionItems.isEmpty {
                        VStack(alignment: .leading, spacing: 14) {
                            Text("合集包含影片 (\(collectionItems.count))")
                                .font(.title3.bold())
                                .padding(.horizontal, 24)

                            LazyVGrid(columns: gridColumns, spacing: 20) {
                                ForEach(collectionItems, id: \.id) { colItem in
                                    NavigationLink {
                                        MediaDetailView(
                                            serverId: colItem.serverId,
                                            itemId: colItem.id,
                                            initialCard: colItem
                                        )
                                    } label: {
                                        MediaPosterCard(card: colItem)
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                            .padding(.horizontal, 24)
                        }
                    }

                    // Seasons & Episodes Browser for TV Series
                    if let bundle = seasonsBundle, !bundle.episodes.isEmpty {
                        VStack(alignment: .leading, spacing: 14) {
                            if bundle.seasons.count > 1 {
                                ScrollView(.horizontal, showsIndicators: false) {
                                    HStack(spacing: 10) {
                                        ForEach(bundle.seasons, id: \.id) { season in
                                            let active = bundle.selectedSeasonId == season.id
                                            Button {
                                                Task { await loadSeason(seasonId: season.id) }
                                            } label: {
                                                Text(season.name)
                                                    .font(.subheadline.bold())
                                                    .padding(.horizontal, 16)
                                                    .padding(.vertical, 8)
                                                    .background(
                                                        active ? LuminaPalette.accent : LuminaPalette.surface,
                                                        in: Capsule()
                                                    )
                                                    .foregroundStyle(.white)
                                            }
                                            .buttonStyle(.plain)
                                        }
                                    }
                                    .padding(.horizontal, 24)
                                }
                            }

                            Text("分集列表 (\(bundle.episodes.count))")
                                .font(.title3.bold())
                                .padding(.horizontal, 24)

                            ScrollView(.horizontal, showsIndicators: false) {
                                LazyHStack(spacing: 16) {
                                    ForEach(bundle.episodes, id: \.id) { ep in
                                        Button {
                                            Task {
                                                await vm.launchEmbyPlayback(
                                                    serverId: serverId,
                                                    itemId: ep.id,
                                                    resumePosition: true,
                                                    seasonNumber: ep.seasonNumber,
                                                    episodeNumber: ep.episodeNumber,
                                                    preloadedEpisodes: bundle.episodes
                                                )
                                            }
                                        } label: {
                                            MediaBackdropCard(card: ep)
                                        }
                                        .buttonStyle(.plain)
                                    }
                                }
                                .padding(.horizontal, 24)
                            }
                        }
                    }

                    // Cast Shelf (Tappable -> Person Filmography Credits!)
                    if let cast = detail?.cast, !cast.isEmpty {
                        VStack(alignment: .leading, spacing: 12) {
                            Text("演职员（点击查看作品集）")
                                .font(.title3.bold())
                                .padding(.horizontal, 24)

                            ScrollView(.horizontal, showsIndicators: false) {
                                LazyHStack(spacing: 16) {
                                    ForEach(Array(cast.enumerated()), id: \.offset) { _, person in
                                        if let pid = person.id, !pid.isEmpty {
                                            NavigationLink {
                                                PersonCreditsView(
                                                    serverId: serverId,
                                                    personId: pid,
                                                    personName: person.name,
                                                    photoUrl: person.photoUrl
                                                )
                                            } label: {
                                                personCell(person)
                                            }
                                            .buttonStyle(.plain)
                                        } else {
                                            personCell(person)
                                        }
                                    }
                                }
                                .padding(.horizontal, 24)
                            }
                        }
                    }

                    // Similar Items Shelf
                    if let similar = detail?.similar, !similar.isEmpty {
                        VStack(alignment: .leading, spacing: 12) {
                            Text("相似推荐")
                                .font(.title3.bold())
                                .padding(.horizontal, 24)

                            ScrollView(.horizontal, showsIndicators: false) {
                                LazyHStack(spacing: 16) {
                                    ForEach(similar, id: \.id) { sim in
                                        NavigationLink {
                                            MediaDetailView(serverId: sim.serverId, itemId: sim.id, initialCard: sim)
                                        } label: {
                                            MediaPosterCard(card: sim)
                                        }
                                        .buttonStyle(.plain)
                                    }
                                }
                                .padding(.horizontal, 24)
                            }
                        }
                    }
                } else if isLoading {
                    ProgressView("正在加载影片详情…")
                        .frame(maxWidth: .infinity, minHeight: 320)
                }
            }
            .padding(.bottom, 44)
        }
        .background(LuminaPalette.canvasBg.ignoresSafeArea())
        .sheet(isPresented: $showSkipRuleSheet) {
            AppleSeriesSkipRuleSheet(seriesKey: itemId)
        }
        .task(id: itemId) {
            await loadFullDetail()
        }
    }

    private func personCell(_ person: FfiPersonCard) -> some View {
        VStack(spacing: 6) {
            RemoteArtworkImage(urlString: person.photoUrl)
                .frame(width: 76, height: 76)
                .clipShape(Circle())
            Text(person.name)
                .font(.caption.bold())
                .foregroundStyle(.white)
                .lineLimit(1)
            if let role = person.role, !role.isEmpty {
                Text(role)
                    .font(.caption2)
                    .foregroundStyle(.white.opacity(0.6))
                    .lineLimit(1)
            }
        }
        .frame(width: 92)
    }

    private var preferredSeriesEpisode: FfiMediaCard? {
        guard let eps = seasonsBundle?.episodes, !eps.isEmpty else { return nil }
        return eps.first(where: { $0.positionSec > 15 })
            ?? eps.first(where: { !$0.isPlayed })
            ?? eps.first
    }

    private var headerHeight: CGFloat {
        #if os(tvOS)
        return 480
        #else
        return 320
        #endif
    }

    private func loadFullDetail() async {
        guard let rt = vm.runtime else { return }
        isLoading = true
        defer { isLoading = false }
        do {
            let det = try await rt.fetchMediaDetail(serverId: serverId, itemId: itemId)
            detail = det
            isFavorite = det.card.isFavorite
            isPlayed = det.card.isPlayed
            selectedVersionId = det.versions.first?.id
            if det.card.itemType == "Series" {
                seasonsBundle = try await rt.fetchSeasonsAndEpisodes(
                    serverId: serverId,
                    seriesId: itemId,
                    seasonId: nil
                )
            } else if det.card.itemType == "BoxSet" {
                collectionItems = (try? await rt.fetchCollectionItems(
                    serverId: serverId,
                    collectionId: itemId
                )) ?? []
            }
        } catch {
            vm.errorMessage = vm.describeError(error)
        }
    }

    private func loadSeason(seasonId: String) async {
        guard let rt = vm.runtime else { return }
        do {
            seasonsBundle = try await rt.fetchSeasonsAndEpisodes(
                serverId: serverId,
                seriesId: itemId,
                seasonId: seasonId
            )
        } catch {
            vm.errorMessage = vm.describeError(error)
        }
    }

    private func toggleFavorite() async {
        guard let rt = vm.runtime else { return }
        let next = !isFavorite
        do {
            try await rt.setItemFavorite(serverId: serverId, itemId: itemId, favorite: next)
            isFavorite = next
        } catch {
            vm.errorMessage = vm.describeError(error)
        }
    }

    private func togglePlayed() async {
        guard let rt = vm.runtime else { return }
        let next = !isPlayed
        do {
            try await rt.setItemPlayed(serverId: serverId, itemId: itemId, played: next)
            isPlayed = next
        } catch {
            vm.errorMessage = vm.describeError(error)
        }
    }

    private func formatDuration(_ sec: Double) -> String {
        let total = max(Int(sec), 0)
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%02d:%02d", m, s)
    }
}

struct PersonCreditsView: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    let serverId: String
    let personId: String
    let personName: String
    let photoUrl: String?

    @State private var items: [FfiMediaCard] = []
    @State private var isLoading = true

    private var gridColumns: [GridItem] {
        #if os(tvOS)
        return [GridItem(.adaptive(minimum: 220, maximum: 250), spacing: 26)]
        #else
        return [GridItem(.adaptive(minimum: 142, maximum: 176), spacing: 16)]
        #endif
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 22) {
                HStack(spacing: 16) {
                    RemoteArtworkImage(urlString: photoUrl)
                        .frame(width: 78, height: 78)
                        .clipShape(Circle())
                    VStack(alignment: .leading, spacing: 4) {
                        Text(personName)
                            .font(.title2.bold())
                            .foregroundStyle(.white)
                        Text("参演 / 执导作品 (\(items.count))")
                            .font(.subheadline)
                            .foregroundStyle(.white.opacity(0.68))
                    }
                    Spacer()
                }
                .padding(.horizontal, 22)
                .padding(.top, 12)

                if isLoading {
                    ProgressView("正在加载作品集…")
                        .frame(maxWidth: .infinity, minHeight: 240)
                } else if items.isEmpty {
                    Text("当前媒体库内暂无关联作品")
                        .foregroundStyle(.white.opacity(0.6))
                        .frame(maxWidth: .infinity, minHeight: 200)
                } else {
                    LazyVGrid(columns: gridColumns, spacing: 20) {
                        ForEach(items, id: \.id) { card in
                            NavigationLink {
                                MediaDetailView(
                                    serverId: card.serverId,
                                    itemId: card.id,
                                    initialCard: card
                                )
                            } label: {
                                MediaPosterCard(card: card)
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.horizontal, 22)
                }
            }
            .padding(.bottom, 36)
        }
        .background(LuminaPalette.canvasBg.ignoresSafeArea())
        .navigationTitle(personName)
        .task(id: personId) {
            guard let rt = vm.runtime else { return }
            isLoading = true
            defer { isLoading = false }
            items = (try? await rt.fetchPersonCredits(serverId: serverId, personId: personId)) ?? []
        }
    }
}
