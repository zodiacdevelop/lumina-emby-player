import SwiftUI

enum LuminaPalette {
    static let canvasBg = Color(red: 0.04, green: 0.04, blue: 0.06)
    static let surface = Color.white.opacity(0.07)
    static let surfaceBorder = Color.white.opacity(0.12)
    static let accent = Color(red: 0.36, green: 0.64, blue: 0.99)
}

struct BadgePill: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.system(size: 10, weight: .bold, design: .rounded))
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(badgeColor.opacity(0.24), in: RoundedRectangle(cornerRadius: 5))
            .overlay(
                RoundedRectangle(cornerRadius: 5)
                    .strokeBorder(badgeColor.opacity(0.55), lineWidth: 0.8)
            )
            .foregroundStyle(badgeColor)
    }

    private var badgeColor: Color {
        switch text.uppercased() {
        case "DOVI", "HDR":
            return Color(red: 0.98, green: 0.76, blue: 0.28)
        case "4K":
            return Color(red: 0.45, green: 0.78, blue: 1.0)
        case "ATMOS", "TRUEHD":
            return Color(red: 0.68, green: 0.55, blue: 1.0)
        default:
            return Color.white.opacity(0.88)
        }
    }
}

struct RemoteArtworkImage: View {
    let urlString: String?
    var contentMode: ContentMode = .fill

    var body: some View {
        if let raw = urlString, let url = URL(string: raw) {
            AsyncImage(url: url) { phase in
                switch phase {
                case .success(let image):
                    image
                        .resizable()
                        .aspectRatio(contentMode: contentMode)
                case .failure:
                    placeholder
                case .empty:
                    placeholder.overlay(ProgressView().tint(.white.opacity(0.5)))
                @unknown default:
                    placeholder
                }
            }
        } else {
            placeholder
        }
    }

    private var placeholder: some View {
        LinearGradient(
            colors: [
                Color(red: 0.11, green: 0.12, blue: 0.17),
                Color(red: 0.06, green: 0.07, blue: 0.10),
            ],
            startPoint: .topLeading,
            endPoint: .bottomTrailing
        )
        .overlay(
            Image(systemName: "film.stack")
                .font(.title3)
                .foregroundStyle(.white.opacity(0.24))
        )
    }
}

struct MediaPosterCard: View {
    let card: FfiMediaCard

    private var cardWidth: CGFloat {
        #if os(tvOS)
        return 230
        #else
        return 146
        #endif
    }

    private var cardHeight: CGFloat {
        cardWidth * 1.5
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ZStack(alignment: .bottomLeading) {
                RemoteArtworkImage(urlString: card.posterUrl)
                    .frame(width: cardWidth, height: cardHeight)
                    .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .strokeBorder(LuminaPalette.surfaceBorder, lineWidth: 1)
                    )

                if !card.badges.isEmpty {
                    HStack(spacing: 4) {
                        ForEach(Array(card.badges.prefix(2)), id: \.self) { b in
                            BadgePill(text: b)
                        }
                    }
                    .padding(8)
                }

                if card.progressPct > 1 {
                    VStack {
                        Spacer()
                        GeometryReader { geo in
                            ZStack(alignment: .leading) {
                                Capsule().fill(Color.black.opacity(0.55))
                                Capsule()
                                    .fill(LuminaPalette.accent)
                                    .frame(width: geo.size.width * CGFloat(min(max(card.progressPct, 0), 100) / 100.0))
                            }
                        }
                        .frame(height: 4)
                        .padding(8)
                    }
                }
            }
            .frame(width: cardWidth, height: cardHeight)

            Text(card.name)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.white)
                .lineLimit(1)
                .frame(width: cardWidth, alignment: .leading)

            HStack(spacing: 6) {
                if let year = card.year {
                    Text(String(year))
                }
                if let rating = card.rating, rating > 0 {
                    Label(String(format: "%.1f", rating), systemImage: "star.fill")
                        .foregroundStyle(.yellow)
                }
            }
            .font(.caption)
            .foregroundStyle(.white.opacity(0.62))
        }
    }
}

struct MediaBackdropCard: View {
    let card: FfiMediaCard

    private var cardWidth: CGFloat {
        #if os(tvOS)
        return 380
        #else
        return 256
        #endif
    }

    private var cardHeight: CGFloat {
        cardWidth * 0.5625
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ZStack(alignment: .bottomLeading) {
                RemoteArtworkImage(urlString: card.backdropUrl ?? card.posterUrl)
                    .frame(width: cardWidth, height: cardHeight)
                    .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                    .overlay(
                        LinearGradient(
                            colors: [.clear, .black.opacity(0.75)],
                            startPoint: .center,
                            endPoint: .bottom
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .strokeBorder(LuminaPalette.surfaceBorder, lineWidth: 1)
                    )

                VStack(alignment: .leading, spacing: 6) {
                    if let s = card.seasonNumber, let e = card.episodeNumber {
                        Text(String(format: "S%02dE%02d", s, e))
                            .font(.caption2.bold())
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(.ultraThinMaterial, in: Capsule())
                    }
                    if card.progressPct > 1 {
                        GeometryReader { geo in
                            ZStack(alignment: .leading) {
                                Capsule().fill(Color.white.opacity(0.24))
                                Capsule()
                                    .fill(LuminaPalette.accent)
                                    .frame(width: geo.size.width * CGFloat(min(card.progressPct, 100) / 100.0))
                            }
                        }
                        .frame(height: 4)
                    }
                }
                .padding(10)
            }
            .frame(width: cardWidth, height: cardHeight)

            Text(card.seriesName ?? card.name)
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(.white)
                .lineLimit(1)
                .frame(width: cardWidth, alignment: .leading)

            if card.seriesName != nil {
                Text(card.name)
                    .font(.caption)
                    .foregroundStyle(.white.opacity(0.65))
                    .lineLimit(1)
                    .frame(width: cardWidth, alignment: .leading)
            }
        }
    }
}
