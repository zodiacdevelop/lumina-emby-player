# Lumina Emby Player

专为 Windows 10/11 打造的类 **Infuse** 原生 HDR10 / 杜比视界直连 Emby 桌面播放器，基于 **Tauri v2 (Rust) + React 19 + TypeScript + `libmpv` (`vo=gpu-next` / `D3D11`)** 构建。

## 核心特性

- **双层原生窗口与双态 HDR / 杜比视界管线**：底层纯 Win32 `HWND` 独占 `Direct3D 11` 10-bit 交换链驱动 `libmpv` (`vo=gpu-next` + `libplacebo`)，顶层透明 WebView2 通过 `SetWindowSubclass` 零延迟同步覆盖；通过 `DXGI` 自动探测当前显示器 HDR 状态（支持播放途中 `Win + Alt + B` 热切换），自动切换原生 HDR10 直通 / DoVi RPU 动态色彩重塑与 SDR 动态峰值色调映射。
- **100% 免转码直连与本地零拷贝代理中继**：全格式 `DirectPlay` 协商免转码直连，内置 `256 MB` 环形预读缓冲；内置本地回环流中继服务，实时同步 Windows 系统代理（Clash / v2rayN）或自定义代理端口，确保接口、海报、弹幕以及 `302` 跨域重定向网盘/海外直链视频流完整走代理规则分流。
- **多服务器与单服多线路测速中枢**：账号 Token 通过 Windows `DPAPI` 本地加密保护；同一订阅账号可绑定多条接入域名一键并发 Ping 测速切线；内置 `Infuse` / `Hills` / `自定义 UA` 客户端标识兼容预设。
- **跨端进度秒级同步**：严格遵循 Emby `Playing` / `Progress` / `Stopped` 状态机，与 macOS / Apple TV 端 Infuse 实时接力。
- **观影增强**：
  - 原生 `libass` 特效字幕满帧渲染，支持直接拖拽本地 `.ass` / `.srt` / `.sup` 文件进窗口挂载，内置视频流哈希特征匹配、Emby 远程字幕及 Assrt 在线字幕搜索。
  - 内置 **弹弹 Play 弹幕引擎**（剧集元数据瞬时匹配 + 前 `16MB` 流哈希匹配 + 手动搜索选集），120/144Hz Canvas 抗重叠渲染。
  - 支持章节片头片尾识别与单剧记忆跳过时长、播放页内跨季选集、长按 `→` 无卡顿临时倍速快进、WASAPI 独占次世代音频源码透传 (`TrueHD Atmos` / `DTS-HD MA`) 与夜间人声增强。

## 本地开发与构建

1. 安装依赖环境：[Node.js LTS](https://nodejs.org/)、[Rust (MSVC)](https://rustup.rs/) 与 Visual Studio 2022 C++ Build Tools。
2. 从 [`shinchiro/mpv-winbuild-cmake`](https://github.com/shinchiro/mpv-winbuild-cmake/releases) 下载 `mpv-dev-x86_64-*.7z`，将 `libmpv-2.dll` 放入 `src-tauri/resources/libmpv-2.dll`。
3. 安装前端依赖并启动或打包：

```powershell
npm install

# 开发模式
npm run tauri dev

# 构建生产级 Release 程序
npm run tauri build
```
