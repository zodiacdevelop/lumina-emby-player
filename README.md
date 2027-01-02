<div align="center">
  <img src="public/app-icon.png" width="96" height="96" alt="Lumina Icon" />
  <h1>Lumina</h1>
  <p>面向 Windows · macOS · iOS / iPadOS · tvOS · Android / Android TV 的全平台原生 HDR / XDR 媒体播放器（Emby · Jellyfin · OpenList / WebDAV / SMB · 电视直播）</p>

  <p>
    <strong>简体中文</strong> · <strong><a href="README_EN.md">English</a></strong>
  </p>

  <p>
    <a href="https://github.com/zodiacdevelop/lumina-emby-player/actions/workflows/build.yml">
      <img src="https://github.com/zodiacdevelop/lumina-emby-player/actions/workflows/build.yml/badge.svg" alt="Build Windows & macOS Release" />
    </a>
    <a href="https://github.com/zodiacdevelop/lumina-emby-player/actions/workflows/mobile-tv.yml">
      <img src="https://github.com/zodiacdevelop/lumina-emby-player/actions/workflows/mobile-tv.yml/badge.svg" alt="Build Mobile & TV Clients" />
    </a>
    <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20iOS%20%7C%20tvOS%20%7C%20Android%20%26%20TV-27272a" alt="Platform" />
    <img src="https://img.shields.io/badge/stack-Tauri%20v2%20%C2%B7%20Rust%20%C2%B7%20libmpv-27272a" alt="Tech Stack" />
    <a href="LICENSE">
      <img src="https://img.shields.io/badge/license-Apache--2.0-27272a" alt="License: Apache-2.0" />
    </a>
  </p>

  <p>
    <a href="#功能特性">功能特性</a> ·
    <a href="#下载与安装">下载与安装</a> ·
    <a href="#快捷键与手势">快捷键与手势</a> ·
    <a href="#架构设计">架构设计</a> ·
    <a href="#从源码构建">从源码构建</a> ·
    <a href="#开源协议">开源协议</a>
  </p>
</div>

---

## 简介

在 macOS 与 Apple TV 上，Infuse 提供了流畅的 Emby 免转码直连与 HDR 观影体验；而在 Windows 桌面端，基于浏览器内核的播放器受限于解码与色彩管线，传统播放器外挂脚本又往往难以兼顾海报墙浏览、`302` 网盘直链代理分流、原生 HDR 输出与字幕弹幕交互。

**Lumina** 基于 **Cargo Workspace（纯 Rust `lumina-core` 核心库 + `lumina-ffi` Mozilla UniFFI 跨端桥接库 + Tauri v2 桌面壳 + 原生 SwiftUI / Jetpack Compose 移动与电视端）** 构建：桌面端（**Windows** 与 **macOS**）定制底层 Direct3D 11 / Apple EDR / `libmpv` 原生音画管线，移动与客厅大屏端（**iOS / iPadOS / Apple TV tvOS** 与 **Android / Android TV**）共享同一套零 UI 依赖的 Rust `lumina-core` 引擎（`302` HTTP Range 流中继、纯 SOCKS5 桥接、本地回环防 SSRF 封面缓存、弹幕匹配、TMDB 刮削与 ChaCha20-Poly1305 端到端全量云同步），并分别对接系统硬件解码与原生安全钥匙串（Apple Keychain / Android Keystore）。

---

## 功能特性

### 双平台原生音画管线（因地制宜发挥平台硬件优势）

| 能力维度 | Windows 10 / 11 原生管线 | macOS 12+ (Apple Silicon & Intel) 原生管线 |
| :--- | :--- | :--- |
| **底层图形与窗口合成** | 双层无边框 Win32 `HWND` + DWM 零边框合成，独占 **Direct3D 11 (`rgb10_a2` 10-bit)** 交换链 | 同窗 **64-bit Float Apple EDR `NSOpenGLView` + 可选 `CAMetalLayer` / MoltenVK `vo=gpu-next`（自动安全回退）** 视图树合成，控制栏具备实时视频高斯毛玻璃 (`-webkit-backdrop-filter`) |
| **硬件解码器** | **D3D11VA** / **NVIDIA NVDEC** 零拷贝硬件解码 | **Apple VideoToolbox** 媒体引擎（原生硬解 4K/8K 10-bit HEVC / AV1 / ProRes，MacBook 超低功耗长续航） |
| **HDR / 杜比视界直通** | 实时联动 `DXGI` (`IDXGIOutput6`) 与 `Win+Alt+B` 热切换，支持 HDR10 PQ 直通与 DoVi RPU 重塑 | 实时读取 `NSScreen` **Apple EDR (Liquid Retina XDR 1600 nits)** 头空余量，支持 XDR 原生直通与 SDR `libplacebo` 动态映射 |
| **音频输出引擎** | **WASAPI** 低延迟音频管线 + HDMI 独占源码透传（TrueHD Atmos / DTS-HD MA / E-AC3） | **CoreAudio** AudioUnit 低延迟输出 + **Hog Mode** 独占采样率直通（适配外置 USB DAC / 功放） |
| **系统安全与网络感知** | Windows **DPAPI** 会话级凭证加密 · 注册表系统代理实时感知 · `IFileOpenDialog` 原生面板 | **macOS 登录钥匙串 (Keychain)** 主密钥加密库 · `scutil --proxy` 实时感知 ClashX / Surge · 原生红绿灯标题栏与 `NSOpenPanel` 访达面板 |
| **电源、媒体键与触控交互** | `SetThreadExecutionState` 观影防息屏 · **Windows SMTC 系统媒体控制卡片**与多媒体键盘切集 · 鼠标侧键全局返回 · 无边框置顶画中画 (PiP) | `IOKit` 防息屏 · **macOS 控制中心 Now Playing / 键盘媒体键 / AirPods 摘下暂停联动** · 跨空间悬浮迷你画中画 (PiP) · 触控板双指调音 / 水平拖拽进度 / 捏合切画幅 · 原生顶栏 `NSMenu` 与 Finder 文件关联 |

### Emby / Jellyfin 双协议直连、离线缓存与代理分流
- **双服务端协议自适应**：原生支持 **Emby** 与 **Jellyfin** 服务端自动识别及双鉴权头兼容，100% 免转码直连（`DirectPlay`），支持同一影片多版本片源（如 `4K DoVi` / `1080p`）与多音轨即时切换，内置 `256 MB` 内存预读缓冲。
- **离线下载缓存与断网进度同步**：支持将电影或单集连同外挂字幕一键缓存至本地（支持 HTTP Range 断点续传）；已缓存剧集自动走本地磁盘秒开，断网观看时的播放进度会在本地暂存并在恢复联网后自动回写至服务端。
- **系统代理实时感知、纯 SOCKS5 隧道桥接与 `302` 回环流中继**：自动读取 Windows 系统代理设置（Clash / v2rayN 等）或手动指定 HTTP / 纯 `socks5://` 代理地址，并通过内置的本地零拷贝 HTTP Range 回环中继转发视频流（跨域 `302` 重定向至网盘 CDN 时自动剥离原始鉴权头），解决 `libmpv` 不遵循系统代理或网盘直链鉴权冲突的问题。
- **多服务器与单服多线路测速**：支持同时管理多个 Emby / Jellyfin 服务器；同一账号可绑定多条接入域名并一键并发延迟测速切线；凭证采用 Windows `DPAPI` 本地加密存储，内置 `Infuse`、`Hills` 与自定义 `Client / User-Agent` 白名单兼容预设。

### WebDAV / SMB 外部存储挂载与 TMDB 海报墙刮削
- **多存储源直接挂载**：无需架设媒体服务器，即可直接挂载 **WebDAV（小雅 Alist / OpenList / 群晖 NAS）**、**Windows SMB 网络共享路径（`\\NAS\Media`）** 以及 **本地硬盘影库目录**。
- **文件名解析与 TMDB 自动刮削**：内置零配置发布组文件名清洗与 `SxxExx` 自动分季归类；配置 TMDB API Key / Token 后可并发抓取高清海报、剧照背景与中文剧情简介（图片经系统代理拉取并持久化缓存于本地磁盘）。
- **独立本地播放器模式**：支持随时通过文件选择器或直接将 `.mkv` / `.mp4` / `.ts` / `.iso` 视频拖入窗口播放，自动挂载同目录外挂字幕、通过本地文件前 `16 MB` 哈希匹配弹幕并记忆历史续播位置。

### 电视直播（IPTV）
- **多格式直播源与节目单**：支持导入在线或本地 **M3U / M3U8 / TXT（`#genre#`）** 订阅列表、接入 Emby / Jellyfin Live TV 频道以及单条流地址即点即播；支持解析 **XMLTV (EPG)** 电子节目单展示当前与下一档节目。
- **多线路聚合与智能直连分流**：自动将同名频道合并为多条备用线路，主源断流时自动容灾切源；针对国内纯 **IPv6** 直播源、局域网 `udpxy` 组播转单播地址及 `rtsp://` 流自动绕过系统代理强制直连，并启用低延迟直播缓冲策略。

### 字幕、弹幕、超分着色器与追剧交互
- **双语双字幕与 HDR 图形字幕压暗**：内置 `libass` 满帧渲染复杂 ASS / SSA 特效字幕，原生支持**主字幕 + 副字幕 (`secondary-sid`) 双语同显**（独立顶部/底部位置、ASS 定位覆盖与独立时间偏移）；支持在 HDR 直通模式下调节字幕峰值亮度（`80 ~ 300 nits`）及蓝光原盘 **PGS (`.sup`) 图形字幕灰阶柔化**；支持拖入本地字幕、服务端远程字幕、**OpenSubtitles REST API v1** 与 Assrt 在线搜索。
- **内置超分滤镜、画面微调与自定义 `mpv.conf`**：内置免外链 **Anime4K（轻量 / 高质还原）**、**电影超分（AMD CAS）** 与 **影院去色带** GLSL 着色器预设并支持导入自定义 `.glsl`；播放页「音画与超分」抽屉支持亮度 / 对比度 / 饱和度 / Gamma / 锐度微调、音频偏移（`audio-delay`）与一键无损 PNG 截图（`S`）；设置页提供安全过滤黑名单保护的专家模式自定义 `mpv.conf`。
- **端到端加密跨设备全量云同步 & 跨服聚合检索**：支持使用 **PBKDF2-HMAC-SHA256 + ChaCha20-Poly1305** 本地口令加密后将**媒体服务器、多线路、IPTV 直播订阅源、WebDAV 外部挂载源、快捷键、跳片头规则与历史**全量同步至 **WebDAV / GitHub 私有 Gist / S3-R2**；`Ctrl/⌘ + K` 支持并发跨所有已连接服务器与外部挂载源聚合搜索；详情页支持可点击演职员作品、合集（BoxSet）与相似影片推荐；外部影库优先解析本地 Kodi/Emby `.nfo` 与本地 `poster.jpg`/`fanart.jpg`，支持多版本归组与手动「修正匹配 (Fix Match)」。
- **家庭与长辈分类过滤（防误触与硬件加密 PIN 锁）**：支持在 Windows、macOS、iOS / iPadOS、Apple TV tvOS 与 Android / Android TV 全端按需隐藏指定的 **Emby / Jellyfin 媒体库视图**、**IPTV 直播分组**、**WebDAV 外部挂载源**及**自定义流派/题材标签**（内置一键 `18+` / 成人分级与敏感词条拦截），在首页焦点横幅、继续观看、最近添加、侧边栏、全局搜索与相似推荐中实现零泄露过滤；可选设置 4–8 位数字管理密码（经本机硬件钥匙串加密存储）锁定设置面板，并支持在加密云同步至父母的客厅电视或平板时默认自动启用过滤。
- **下一集后台预缓冲 & Jellyfin Media Segments**：在剧集末尾自动预解析下一集 `PlaybackInfo` 并预热 302 CDN 连接实现秒切；原生兼容 Jellyfin 10.10+ **Media Segments API** 自动识别片头片尾区间。
- **全场景进度条悬停画面预览与高帧率弹幕引擎**：完整兼容 Emby `.bif`、Jellyfin 网格雪碧图与 `libmpv` 离屏实时关键帧缩略图提取；接入弹弹 Play 弹幕库（元数据 + 前 `16 MB` 哈希精准匹配）；预挂载 `scaletempo` 滤镜实现长按 `→` 静默无顿挫倍速快进。

### 桌面体验、自定义快捷键与 GitHub 在线更新
- **GitHub Releases 在线热更新**：内置遵循当前代理配置的更新检查与自更新引擎，自动识别便携版（Portable ZIP 退出后静默覆盖重启）与安装版（NSIS Setup），并针对 `SHA256SUMS.txt` 执行下载流式完整性校验。
- **系统托盘常驻与原生右键菜单**：支持关闭主窗口时选择「最小化到系统托盘」或「直接退出」（隐藏至托盘时自动暂停解码释放 GPU 资源）；全站与播放画面均配备原生质感右键上下文菜单（支持一键切换 `16:9` / `21:9` / `4:3` / `铺满裁切` 画幅比例、倍速、音轨字幕及资源管理器定位）。
- **全键位自定义与轻量浏览**：内置交互式快捷键录制与冲突自动迁移；采用 `embyimg://` 本地磁盘图片缓存协议（512 MB LRU 自动限额）与高频播放状态隔离架构，兼顾海报墙流畅浏览与低资源占用。

---

## 下载与安装

### 获取预编译包
可在仓库的 [Releases](https://github.com/zodiacdevelop/lumina-emby-player/releases) 页面下载正式发布版本，或前往 [GitHub Actions](https://github.com/zodiacdevelop/lumina-emby-player/actions/workflows/build.yml) 点开最新一次构建记录下载对应平台产物：

- **macOS Apple Silicon (`Lumina-macOS-arm64.dmg`)**：适用于 M1 / M2 / M3 / M4 系列 Mac，已将 `libmpv.2.dylib` 及完整依赖打包进 `Lumina.app/Contents/Frameworks`，无需额外安装 Homebrew，拖入 `Applications` 即可开箱运行（如遇首次打开未公证提示，可在终端执行 `xattr -cr /Applications/Lumina.app`）。
- **macOS Intel (`Lumina-macOS-x64.dmg`)**：适用于 Intel x86_64 处理器 Mac，同样内置完整 `libmpv` 运行库。
- **Windows 安装版 (`Lumina_*_x64-setup.exe`)**：Windows 10 / 11 NSIS 安装包，已内置 `libmpv-2.dll`。
- **Windows 便携版 (`Lumina-Windows-x64-Portable.zip`)**：免安装绿色版，解压至任意目录后运行 `Lumina.exe`。
- **Android 手机 / 平板 / Android TV 通用安装包 (`Lumina-Android-Mobile-TV-Universal.apk`)**：单 APK 同时适配触屏手机平板（亮度/音量手势、横滑 Trickplay 预览、长按倍速、原生画中画 PiP）与 Android TV / Google TV 电视盒子遥控器导航及 `23.976Hz / 24Hz / 60Hz` 自动帧率匹配（AFR）。
- **iOS / iPadOS & Apple TV tvOS 真机侧载包与框架 (`Lumina-iOS-arm64-unsigned.ipa` / `LuminaTV-tvOS-arm64-unsigned.ipa` / `LuminaCoreFFI-iOS-tvOS.xcframework.zip`)**：内置 `AVPlayer` + `MPVKit (libmpv + Metal + VideoToolbox)` 双播放引擎（100% 直连播放 `.mkv` 蓝光原盘、ASS 特效字幕与 PGS 图形字幕）及 tvOS 自动帧率/HDR 匹配；未签名 `.ipa` 可直接通过 AltStore / SideStore / Sideloadly / TrollStore 或自签工具安装至真机。

### 运行环境要求
- **macOS**：macOS 12.0 Monterey 及以上（原生支持 Apple Silicon `arm64` 与 Intel `x64`，在配备 Liquid Retina XDR 或外接 HDR 显示器的 Mac 上自动启用 Apple EDR 扩展动态范围输出）
- **Windows**：Windows 10（1809 及以上）或 Windows 11（64 位，系统自带 WebView2 与 Direct3D 11）

---

## 快捷键与手势

> 所有键盘快捷键均支持在「设置 → 快捷键」中点击录制自定义按键、解绑或一键恢复默认。

| 默认按键 / 手势 | 功能说明 |
| :--- | :--- |
| `Space` / 单击画面 | 播放 / 暂停 |
| `F` / `F11` / 双击画面 | 切换原生无边框全屏 |
| 短按 `→` / `←` | 快进 5 秒 / 快退 5 秒 |
| 长按 `→` | 临时倍速快进（默认 `2.5x`，可在设置中调整；松开即恢复原倍速） |
| `↑` / `↓` | 音量增加 5% / 降低 5%（上限 150%） |
| `M` | 静音 / 取消静音 |
| `[` / `]` | 常驻播放倍速 `-0.25x` / `+0.25x` |
| `,` / `.` | 逐帧后退 / 逐帧前进 |
| `Z` / `X` | 字幕时间轴偏移 `-0.1s` / `+0.1s` |
| `D` | 开启 / 关闭弹幕显示 |
| `E` | 打开 / 收起播放内选集抽屉（点播）或频道列表抽屉（直播） |
| `PageUp` / `PageDown` | 电视直播模式下快速切换上一频道 / 下一频道 |
| `Enter` | 位于片头或片尾区间时，快速跳过片头 / 立即播放下一集 |
| `Tab` / `I` | 显示 / 隐藏实时渲染管线与网络统计面板 |
| `Ctrl + K` | 打开全局搜索面板 |
| `Esc` / 鼠标后退侧键 | 依次关闭抽屉、退出全屏、结束播放或返回上一级页面 |
| 拖入视频 / 字幕 / M3U 文件 | 拖入视频直接本地播放；播放中拖入字幕即时挂载；主界面拖入 `.m3u` 自动导入直播源 |

---

## 架构设计

```mermaid
flowchart TB
  subgraph UI["顶层透明窗口 · WebView2 (React 19 + TypeScript)"]
    Shell["海报墙 · 详情页 · 播放控制栏"]
    Danmaku["高帧率 Canvas 弹幕层"]
  end

  subgraph Core["Rust 原生核心层 · Tauri v2"]
    Compositor["Win32 双窗口合成器 & DXGI HDR 探测"]
    Emby["Emby 直连会话 & DPAPI 凭证加密"]
    Proxy["系统代理感知 & 本地 HTTP Range 流中继"]
    ImgCache["embyimg:// 本地磁盘图片缓存协议"]
    MpvFFI["libmpv 动态加载 FFI 引擎"]
  end

  subgraph Video["底层视频宿主窗口 · Win32 HWND"]
    SwapChain["libmpv (vo=gpu-next · libplacebo · D3D11 10-bit)"]
  end

  Shell <-->|Tauri IPC| Emby
  Shell <-->|Tauri IPC| MpvFFI
  Shell -->|embyimg://| ImgCache
  Compositor -->|SetWindowSubclass 同步坐标与 Z 序| Video
  MpvFFI --> SwapChain
  SwapChain -->|HTTP Range| Proxy
  Proxy -->|遵循系统代理 / 直连 + 302 跟随| Remote["Emby 服务端 & 网盘 / CDN 媒体源"]
  Emby --> Remote
```

### 目录结构（Cargo Workspace）

```text
lumina-emby-player/
├── Cargo.toml                  # Rust Cargo Workspace 根配置
├── .github/workflows/
│   ├── build.yml               # Windows x64 + macOS arm64/x64 桌面端 CI、公证钩子与发版
│   └── mobile-tv.yml           # iOS / iPadOS / tvOS (Xcode) + Android / Android TV (NDK/Gradle) 自动化构建与发版
├── scripts/
│   ├── build-apple-xcframework.sh # 四切片 LuminaCoreFFI.xcframework 与 Swift UniFFI 绑定一键构建脚本
│   └── build-android-jni.sh    # cargo-ndk 双架构 liblumina_ffi.so 与 Kotlin UniFFI 绑定一键构建脚本
├── clients/
│   ├── apple/                  # iOS 17+ / iPadOS 17+ / tvOS 17+ 原生 SwiftUI + AVKit + Keychain + Canvas 弹幕客户端
│   └── android/                # Android 8.0+ 手机/平板 & Android TV Leanback 原生 Jetpack Compose + Media3 + Keystore 客户端
├── crates/
│   ├── lumina-core/            # 零 UI/Tauri 依赖的跨平台纯 Rust 核心库
│   │   └── src/
│   │       ├── traits.rs       # 平台抽象 Trait（CoreEventSink / CoreSpawner / SecretVault）
│   │       ├── content_filter.rs # 家庭与长辈分类过滤引擎（媒体库/分级/流派/直播组/外部源零泄露拦截与常量时间 PIN 校验）
│   │       ├── media_ext.rs    # 媒体扩展名与图片协议 URL 规范化
│   │       ├── emby.rs         # Emby / Jellyfin 双协议客户端、Media Segments、演职员/合集/相似推荐
│   │       ├── proxy.rs        # 系统代理感知、纯 SOCKS5 隧道桥接与 302 HTTP Range 流中继
│   │       ├── sync.rs         # PBKDF2-HMAC-SHA256 + ChaCha20-Poly1305 端到端加密全量云同步
│   │       ├── sources.rs      # WebDAV / 本地 / SMB 扫描、.nfo 解析、多版本归组与 TMDB / Fix Match
│   │       ├── shaders.rs      # 内置 Anime4K / AMD CAS / 去色带 GLSL 着色器与计划解析
│   │       ├── downloads.rs    # HTTP Range 断点续传离线队列与断网进度回写
│   │       ├── iptv.rs         # M3U / TXT 聚合、IPv6 分流与 XMLTV EPG
│   │       ├── danmaku.rs      # 弹弹 Play 16MB 哈希匹配与弹幕解析
│   │       ├── subtitle.rs     # 远程字幕、OpenSubtitles 哈希与 Assrt 检索
│   │       ├── trickplay.rs    # Emby .bif 与 Jellyfin 网格雪碧图解析
│   │       ├── storage.rs      # 原子配置持久化与 DPAPI / ChaCha20-Poly1305 Keychain 密钥库
│   │       └── fs_utils.rs     # 原子 JSON 写盘与磁盘缓存 LRU 淘汰
│   └── lumina-ffi/             # Mozilla UniFFI 0.28 跨端桥接层（导出 iOS/tvOS Swift 与 Android/TV Kotlin）
│       └── src/
│           ├── lib.rs          # LuminaCoreRuntime 强类型接口、FfiSecretVault 与异步 Tokio 运行时桥接
│           ├── artwork.rs      # 127.0.0.1 本地防 SSRF 磁盘缓存封面中继服务（支持 SOCKS5/HTTP 代理）
│           └── bin/lumina-bindgen.rs # Swift / Kotlin 原生绑定代码生成 CLI
├── src/                        # 桌面端 React 19 + TypeScript + Tailwind CSS v4 界面层
└── src-tauri/                  # 桌面端原生壳（Tauri v2 + Win32/macOS 合成器 + libmpv FFI）
    └── src/
        ├── compositor.rs       # Win32 DWM 与 macOS NSOpenGLView/CAMetalLayer 合成、跨空间 PiP 与 HDR/EDR 检测
        ├── media_controls.rs   # macOS Now Playing / 媒体键 / AirPods 与 Windows SMTC 系统媒体控制中心
        ├── mpv.rs              # libmpv 动态 FFI、双字幕、着色器、色彩 EQ、无损截图与自定义 mpv.conf
        ├── thumbnailer.rs      # 基于 libmpv 离屏渲染的客户端实时关键帧缩略图引擎
        ├── protocol.rs         # embyimg:// 本地图片/安全目录海报/远程防 SSRF 缓存协议
        ├── dialogs.rs          # 原生 Win32 IFileOpenDialog 与 macOS UTType NSOpenPanel
        ├── updater.rs          # GitHub Releases 在线检查、SHA-256 校验与双端自更新
        └── lib.rs              # Tauri 命令桥接、系统托盘、macOS 原生 NSMenu 与 Finder 文件关联
```

详细的架构选型与模块设计说明可参阅 [`docs/requirements-and-design.md`](docs/requirements-and-design.md)。

---

## 从源码构建

### macOS 本地开发与构建
1. 安装 [Node.js](https://nodejs.org/) (20+)、[Rust](https://rustup.rs/) stable 工具链与 Xcode Command Line Tools (`xcode-select --install`)。
2. 通过 Homebrew 安装 `libmpv`（Lumina 在开发模式下会自动检索 `/opt/homebrew/lib/libmpv.2.dylib` 或 `/usr/local/lib/libmpv.2.dylib`）：
   ```bash
   brew install mpv dylibbundler
   npm install
   npm run tauri dev
   ```
3. 构建独立 `.app` 包：`npx tauri build --bundles app`（参考 `.github/workflows/build.yml` 中的 `dylibbundler` 步骤即可将 `libmpv.2.dylib` 封装入 `Contents/Frameworks`）。

### Windows 本地开发与构建
1. 安装 [Node.js](https://nodejs.org/) (20+)、[Rust](https://rustup.rs/) stable (`x86_64-pc-windows-msvc`) 与 [Visual Studio 2022 C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)。
2. 从 [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases) 下载 `mpv-dev-x86_64-*.7z`，将 `libmpv-2.dll` 放入 `src-tauri/resources/libmpv-2.dll`。
3. 安装依赖并运行：
   ```powershell
   npm install
   npm run tauri dev
   npm run tauri build
   ```

### 构建 iOS / iPadOS / tvOS 与 Android / Android TV 原生客户端
```bash
# 1. Apple 生态（iOS / iPadOS / Apple TV tvOS）：生成四切片 XCFramework 与 Xcode 工程
./scripts/build-apple-xcframework.sh
cd clients/apple && xcodegen generate
open LuminaApple.xcodeproj   # 选择 LuminaIOS 或 LuminaTV 真机/模拟器签名运行

# 2. Android 手机 / 平板 / Android TV：编译 JNI 动态库并打包通用 Release APK
./scripts/build-android-jni.sh
cd clients/android && gradle assembleRelease
```

---

## 开源协议

Lumina 源代码采用 [Apache License 2.0](LICENSE) 协议开源。

预编译发行包中动态链接或随附的第三方运行库（如 `libmpv`、`FFmpeg`、`MoltenVK` 等）继续遵循其各自上游开源协议。

---

## 致谢

- [mpv](https://mpv.io/) & [libplacebo](https://code.videolan.org/videolan/libplacebo) — 核心音视频解码、色彩管理与 HDR 色调映射管线
- [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake) — Windows 平台 `libmpv` 预编译构建
- [Tauri](https://v2.tauri.app/) — 轻量跨平台桌面应用框架
- [弹弹 Play](https://www.dandanplay.com/) — 开放弹幕匹配与检索接口
