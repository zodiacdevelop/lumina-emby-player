import SwiftUI

struct RootTabView: View {
    @EnvironmentObject private var vm: LuminaAppViewModel
    @State private var selectedTab = 0

    var body: some View {
        ZStack(alignment: .top) {
            TabView(selection: $selectedTab) {
                NavigationStack {
                    HomeDashboardView()
                }
                .tabItem {
                    Label("首页", systemImage: "play.tv.fill")
                }
                .tag(0)

                NavigationStack {
                    LibraryBrowserView()
                }
                .tabItem {
                    Label("媒体库", systemImage: "square.grid.3x3.fill")
                }
                .tag(1)

                NavigationStack {
                    ExternalSourcesView()
                }
                .tabItem {
                    Label("挂载源", systemImage: "externaldrive.connected.to.line.below.fill")
                }
                .tag(2)

                NavigationStack {
                    LiveTvView()
                }
                .tabItem {
                    Label("电视直播", systemImage: "antenna.radiowaves.left.and.right")
                }
                .tag(3)

                NavigationStack {
                    GlobalSearchView()
                }
                .tabItem {
                    Label("搜索", systemImage: "magnifyingglass")
                }
                .tag(4)

                NavigationStack {
                    SettingsAndSyncView()
                }
                .tabItem {
                    Label("设置与同步", systemImage: "gearshape.2.fill")
                }
                .tag(5)
            }
            .tint(Color(red: 0.38, green: 0.65, blue: 0.98))

            if let msg = vm.bannerMessage ?? vm.errorMessage {
                let isErr = vm.errorMessage != nil
                HStack(spacing: 10) {
                    Image(systemName: isErr ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                        .foregroundStyle(isErr ? Color.red : Color.green)
                    Text(msg)
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(.white)
                        .lineLimit(2)
                    Spacer(minLength: 8)
                    Button("关闭") {
                        vm.bannerMessage = nil
                        vm.errorMessage = nil
                    }
                    .font(.caption.bold())
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .background(.ultraThinMaterial, in: Capsule())
                .padding(.horizontal, 20)
                .padding(.top, 8)
                .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
        .fullScreenCover(item: $vm.activePlayback) { ticket in
            NativePlayerView(ticket: ticket)
                .environmentObject(vm)
        }
    }
}
