cask "lumina" do
  arch arm: "arm64", intel: "x64"

  version "0.5.0"
  sha256 :no_check

  url "https://github.com/zodiacdevelop/lumina-emby-player/releases/download/v#{version}/Lumina-macOS-#{arch}.dmg"
  name "Lumina"
  desc "Native HDR/XDR cross-platform media player for Emby, Jellyfin, OpenList, WebDAV & SMB"
  homepage "https://github.com/zodiacdevelop/lumina-emby-player"

  livecheck do
    url :url
    strategy :github_latest
  end

  auto_updates true
  depends_on macos: ">= :monterey"

  app "Lumina.app"

  postflight do
    system_command "/usr/bin/xattr",
                   args: ["-cr", "#{appdir}/Lumina.app"],
                   sudo: false
  end

  zap trash: [
    "~/Library/Application Support/com.lumina.embyplayer",
    "~/Library/Caches/com.lumina.embyplayer",
    "~/Library/Preferences/com.lumina.embyplayer.plist",
    "~/Library/Saved Application State/com.lumina.embyplayer.savedState",
  ]
end
