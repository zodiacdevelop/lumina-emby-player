# Lumina Emby Player — 需求规格与系统架构设计

> 本文档为项目归档版架构设计，完整定义了多服多线路中枢、直连智能缓存、Windows 双层原生 D3D11 HDR10/DoVi 播放引擎、弹弹 Play 弹幕与跨端进度同步方案。

## 核心架构概要
- **前端界面与弹幕层**：React 19 + TypeScript + Tailwind CSS v4 + Zustand + 高帧率 Canvas 弹幕渲染器
- **原生核心与编排层**：Tauri v2 (Rust) + `windows-rs` (Win32 `SetWindowSubclass` 零延迟双窗同步 + `DXGI` HDR 状态探测 + `DPAPI` 凭证保护)
- **音画解码层**：`libmpv-2.dll` 动态 FFI (`vo=gpu-next`, `gpu-api=d3d11`, `hwdec=d3d11va`, `libplacebo` HDR10 直通 / DoVi 重塑 / SDR 动态色调映射, `libass` 特效字幕, `WASAPI` 音频解码与独占源码透传)
- **Emby 协议层**：全格式 `DirectPlay` 免转码 `DeviceProfile`、客户端 UA 白名单兼容预设（Infuse 兼容模式）、单服多线路 Ping 测速切换、10s 心跳与事件驱动进度双向同步
