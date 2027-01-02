# Package Managers & True-Device Sideloading Guide

## 1. macOS Homebrew Cask

Users can install Lumina directly from the Cask formula in [`homebrew/lumina.rb`](homebrew/lumina.rb) (which automatically clears Gatekeeper quarantine via `postflight` and selects `arm64` or `x64`):

```bash
brew install --cask ./packaging/homebrew/lumina.rb
```

To host your own Homebrew Tap (`zodiacdevelop/homebrew-tap`), copy `packaging/homebrew/lumina.rb` into `Casks/lumina.rb` in that repository so users can run:

```bash
brew tap zodiacdevelop/tap
brew install --cask lumina
```

## 2. Windows Winget Manifest

[`winget/ZodiacDevelop.Lumina.yaml`](winget/ZodiacDevelop.Lumina.yaml) conforms to the Winget `1.6.0` singleton schema. After each GitHub Release finishes publishing `SHA256SUMS.txt`, replace `InstallerSha256` with the SHA-256 hash of `Lumina_<version>_x64-setup.exe` and validate locally on Windows with:

```powershell
winget validate --manifest .\packaging\winget\
```

## 3. iOS / iPadOS & Apple TV tvOS Real-Device Sideloading (`.ipa`)

Every release publishes ad-hoc signed device packages:

- **`Lumina-iOS-arm64-unsigned.ipa`** (Universal iPhone & iPad, Dual-Engine `AVPlayer` + `MPVKit` `libmpv` Metal / VideoToolbox)
- **`LuminaTV-tvOS-arm64-unsigned.ipa`** (Apple TV 4K tvOS 17+, HDMI Auto Frame Rate & HDR/DoVi matching + `MPVKit` Metal)

Install onto real devices using any standard sideload tool:
- **AltStore / SideStore**: Open the `.ipa` on iPhone/iPad and sign with your free or paid Apple ID.
- **Sideloadly / Apple Configurator / Xcode**: Drag `Lumina-iOS-arm64-unsigned.ipa` or `LuminaTV-tvOS-arm64-unsigned.ipa` (wired or wireless Apple TV pairing) and sign with your Apple ID.
- **TrollStore**: Direct one-tap install with zero re-signing required (ad-hoc Mach-O signatures are pre-applied in CI).
