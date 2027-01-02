import SwiftUI

@main
struct LuminaAppleApp: App {
    @StateObject private var viewModel = LuminaAppViewModel()

    var body: some Scene {
        WindowGroup {
            RootTabView()
                .environmentObject(viewModel)
                .preferredColorScheme(.dark)
        }
    }
}
