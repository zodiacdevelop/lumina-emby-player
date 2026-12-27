<div align="center">
  <img src="public/app-icon.png" width="96" height="96" alt="Lumina Icon" />
  <h1>Lumina</h1>
  <p>面向 Windows 10 / 11 的原生 HDR10 / 杜比视界 Emby 直连桌面播放器</p>

  <p>
    <a href="https://github.com/zodiacdevelop/lumina-emby-player/actions/workflows/build.yml">
      <img src="https://github.com/zodiacdevelop/lumina-emby-player/actions/workflows/build.yml/badge.svg" alt="Build Windows Release" />
    </a>
    <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20(x64)-27272a" alt="Platform" />
    <img src="https://img.shields.io/badge/stack-Tauri%20v2%20%C2%B7%20Rust%20%C2%B7%20libmpv-27272a" alt="Tech Stack" />
  </p>

  <p>
    <a href="#功能特性">功能特性</a> ·
    <a href="#下载与安装">下载与安装</a> ·
    <a href="#快捷键与手势">快捷键与手势</a> ·
    <a href="#架构设计">架构设计</a> ·
    <a href="#从源码构建">从源码构建</a>
  </p>
</div>

---

## 简介

在 macOS 与 Apple TV 上，Infuse 提供了流畅的 Emby 免转码直连与 HDR 观影体验；而在 Windows 桌面端，基于浏览器内核的播放器受限于解码与色彩管线，传统播放器外挂脚本又往往难以兼顾海报墙浏览、`302` 网盘直链代理分流、原生 HDR 输出与字幕弹幕交互。

**Lumina** 基于 **Tauri v2 (Rust) + React 19 + `libmpv` (`vo=gpu-next`)** 构建，采用双层原生 Win32 窗口合成架构：底层由独立原生窗口独占 Direct3D 11 10-bit 交换链完成视频渲染，顶层通过透明 WebView2 呈现克制、干净的海报墙与播放控制界面，在 Windows 上提供开箱即用的 Emby 直连体验。

---

## 功能特性

### 原生音画管线
- **双窗口 D3D11 10-bit 渲染**：底层独立 Win32 `HWND` 直接承载 `libmpv`（`vo=gpu-next`、`gpu-api=d3d11`、`rgb10_a2` 10-bit 交换链），绕过 Web 纹理合成的 8-bit SDR 色彩钳制，由 Windows DWM 硬件直接叠加透明控制层。
- **双态自适应 HDR / 杜比视界**：通过 `DXGI`（`IDXGIOutput6`）实时检测当前显示器 HDR 状态（支持播放途中通过 `Win + Alt + B` 热切换）：
  - **HDR 显示器开启时**：自动启用 PQ 色彩空间原生直通与 Dolby Vision RPU 动态元数据重塑。
  - **SDR 显示器或关闭 HDR 时**：自动切换至 `libplacebo` 动态峰值检测与样条色调映射（Spline Tone-Mapping），避免画面过曝发灰。
- **次世代音频直通与夜间模式**：支持 `WASAPI` 独占模式源码透传（`TrueHD Atmos`、`DTS-HD MA`、`EAC3`），并提供动态范围压缩（夜间人声增强）。

### Emby 直连、多线路与代理分流
- **100% 免转码直连 (`DirectPlay`)**：全格式强制直连协商，规避服务端转码开销；支持同一影片多版本片源（如 `4K DoVi` / `1080p`）与多音轨即时切换，内置 `256 MB` 内存预读缓冲。
- **系统代理实时感知与 `302` 回环流中继**：自动读取 Windows 系统代理设置（Clash / v2rayN 等）或自定义代理地址，并通过内置的本地零拷贝 HTTP Range 回环中继转发视频流，解决 `libmpv` 在 `302` 跨域重定向至网盘或海外 CDN 直链时不遵循系统代理的问题。
- **多服务器与单服多线路测速**：支持管理多个 Emby 服务器；同一订阅账号可绑定多条接入域名（主线路、反代节点、优选线路等）并一键并发延迟测速切线。
- **凭证加密与客户端白名单兼容**：账号 Token 使用 Windows `DPAPI` 本地加密存储；内置 `Infuse`、`Hills` 与自定义 `Client / User-Agent` 标识预设，兼容配置了客户端白名单的 Emby 服务。
- **跨设备进度同步**：完整实现 Emby `Playing` / `Progress` / `Stopped` 状态上报及窗口关闭即时回写，与 macOS / iOS / Apple TV 端 Infuse 双向同步播放进度。

### 字幕、弹幕与追剧交互
- **多源字幕支持**：内置 `libass` 满帧渲染复杂 ASS / SSA 特效字幕；支持将本地 `.ass` / `.ssa` / `.srt` / `.vtt` / `.sup` 字幕文件直接拖入窗口挂载，支持 Emby 远程外挂字幕切换、Assrt 在线字幕搜索及 `0.1s` 步进时间轴偏移调节。
- **高帧率弹幕引擎**：接入弹弹 Play 弹幕库，支持按剧集元数据自动匹配、读取视频流前 `16 MB` 计算哈希精准匹配以及手动搜索选集；采用独立 Canvas 轨道防重叠排版，可调节显示区域、字号、透明度、滚动速度与同屏上限。
- **追剧细节打磨**：
  - 支持读取 Emby 章节标记自动跳过或按键跳过片头 / 片尾，片尾自动连播下一集。
  - 播放界面内置跨季选集抽屉（快捷键 `E`），无需退回详情页即可切集。
  - 常驻预挂载低延迟 `scaletempo` 音频变速滤镜，长按 `→` 触发临时倍速快进与松开恢复原速全程无画面顿挫，且全屏长按快进时不会误唤醒底部控制栏。

### 轻量媒体库浏览
- 采用按需直连分页加载结合 `embyimg://` 本地磁盘图片持久化缓存协议，启动时无需全库扫盘同步；支持海报墙滚动位置记忆、`Ctrl + K` 全局快速搜索及鼠标侧键全局后退。

---

## 下载与安装

### 获取预编译包
可在仓库的 [Releases](https://github.com/zodiacdevelop/lumina-emby-player/releases) 页面下载正式发布版本，或前往 [GitHub Actions](https://github.com/zodiacdevelop/lumina-emby-player/actions/workflows/build.yml) 点开最新一次成功的构建记录，在页面底部的 **Artifacts** 区域下载 `Lumina-Windows-x64`：

- **安装版 (`Lumina_*_x64-setup.exe`)**：Windows NSIS 安装包，已内置 `libmpv-2.dll`，安装后即可直接运行。
- **便携版 (`Lumina-Windows-x64-Portable.zip`)**：免安装绿色版，解压至任意目录后运行 `Lumina.exe`（请保持 `Lumina.exe` 与同目录下的 `libmpv-2.dll` 位于同一文件夹）。

### 运行环境要求
- **操作系统**：Windows 10（1809 及以上）或 Windows 11（64 位）
- **运行库**：Microsoft Edge WebView2 Runtime（Windows 11 与新版 Windows 10 已系统自带）
- **图形硬件**：支持 Direct3D 11 的显卡与驱动（如需 HDR10 原生直通，请在 Windows「系统 → 屏幕 → 使用 HDR」中开启对应显示器的 HDR 开关）

---

## 快捷键与手势

| 按键 / 手势 | 功能说明 |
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
| `E` | 打开 / 收起播放内选集抽屉（剧集播放时） |
| `Enter` | 位于片头或片尾区间时，快速跳过片头 / 立即播放下一集 |
| `Tab` / `I` | 显示 / 隐藏实时渲染管线与网络统计面板 |
| `Ctrl + K` | 打开全局搜索面板 |
| `Esc` / 鼠标后退侧键 | 依次关闭抽屉、退出全屏、结束播放或返回上一级页面 |
| 拖入字幕文件 | 即时挂载本地 `.ass` / `.ssa` / `.srt` / `.vtt` / `.sup` 外挂字幕 |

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

### 目录结构

```text
lumina-emby-player/
├── .github/workflows/
│   └── build.yml               # GitHub Actions 自动化构建与发版工作流
├── docs/
│   └── requirements-and-design.md
├── public/
│   └── app-icon.png
├── src/                        # 前端界面层 (React 19 + TypeScript + Tailwind CSS v4)
│   ├── components/
│   │   ├── layout/             # 自定义无边框标题栏与侧边导航栏
│   │   ├── media/              # 海报卡片与观看进度组件
│   │   ├── modals/             # 服务器接入、多线路测速与全局搜索弹窗
│   │   └── player/             # 透明播放控制层、自定义时间轴与 Canvas 弹幕组件
│   ├── pages/                  # 首页、媒体库、详情页与设置页
│   ├── stores/                 # Zustand 状态管理与播放会话编排
│   └── types/                  # Emby 接口模型与媒体信息格式化工具
└── src-tauri/                  # 原生后端层 (Rust + Tauri v2 + Win32 / DXGI)
    ├── resources/              # 运行时资源目录 (放置 libmpv-2.dll)
    └── src/
        ├── compositor.rs       # Win32 双窗口 Z 序绑定、无边框全屏与 DXGI HDR 检测
        ├── mpv.rs              # libmpv 动态 FFI 绑定与音画渲染参数管线
        ├── proxy.rs            # Windows 注册表代理读取与本地零拷贝 HTTP Range 流中继
        ├── emby.rs             # Emby REST 客户端、DirectPlay 协商与多线路并发测速
        ├── danmaku.rs          # 弹弹 Play 16MB 流哈希计算、剧集匹配与弹幕解析
        ├── subtitle.rs         # Emby 远程字幕下载与 Assrt 在线字幕检索
        ├── storage.rs          # 本地配置持久化与 Windows DPAPI 加密
        └── lib.rs              # embyimg:// 磁盘图片缓存协议与 Tauri 命令入口
```

详细的架构选型与模块设计说明可参阅 [`docs/requirements-and-design.md`](docs/requirements-and-design.md)。

---

## 从源码构建

### 1. 准备开发环境
- [Node.js](https://nodejs.org/) 20 或更高版本
- [Rust](https://rustup.rs/) stable 工具链（`x86_64-pc-windows-msvc`）
- [Visual Studio 2022 C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)（勾选「使用 C++ 的桌面开发」）

### 2. 放置 `libmpv-2.dll`
从 [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake/releases) 下载最新的 `mpv-dev-x86_64-*.7z`（支持 `vo=gpu-next` 与 `libplacebo`），解压其中的 `libmpv-2.dll` 并放入以下路径：

```text
src-tauri/resources/libmpv-2.dll
```

### 3. 安装依赖并运行

```powershell
# 克隆仓库
git clone https://github.com/zodiacdevelop/lumina-emby-player.git
cd lumina-emby-player

# 安装前端依赖
npm install

# 启动本地开发调试
npm run tauri dev

# 构建 Release 安装包 (产物位于 src-tauri/target/release/bundle/nsis/)
npm run tauri build
```

---

## 致谢

- [mpv](https://mpv.io/) & [libplacebo](https://code.videolan.org/videolan/libplacebo) — 核心音视频解码、色彩管理与 HDR 色调映射管线
- [shinchiro/mpv-winbuild-cmake](https://github.com/shinchiro/mpv-winbuild-cmake) — Windows 平台 `libmpv` 预编译构建
- [Tauri](https://v2.tauri.app/) — 轻量跨平台桌面应用框架
- [弹弹 Play](https://www.dandanplay.com/) — 开放弹幕匹配与检索接口
