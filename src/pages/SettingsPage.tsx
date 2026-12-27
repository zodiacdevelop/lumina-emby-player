import React, { useEffect, useRef } from "react";
import { RefreshCw } from "lucide-react";
import { useAppStore } from "../stores/useAppStore";
import { formatBytes } from "../types/emby";

export const SettingsPage: React.FC = () => {
  const {
    settings,
    proxyStatus,
    monitorHdr,
    mpvAvailable,
    cacheSizeBytes,
    updateSettings,
    refreshProxyStatus,
    clearCache,
  } = useAppStore();

  const rootRef = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    const mainEl = rootRef.current?.closest("main");
    if (mainEl) mainEl.scrollTop = 0;
  }, []);

  return (
    <div
      ref={rootRef}
      className="mx-auto max-w-2xl space-y-7 px-8 pt-14 pb-16 text-xs"
    >
      <div>
        <h1 className="text-xl font-bold tracking-tight text-white">设置</h1>
      </div>

      {/* 网络 */}
      <SettingsGroup title="网络">
        <SettingsRow
          label="代理模式"
          desc={
            proxyStatus.effectiveProxyUrl
              ? `当前生效：${proxyStatus.summaryLabel}`
              : "直连模式（未检测到活动系统代理）"
          }
          right={
            <div className="flex items-center gap-1.5">
              <select
                value={settings.proxyMode}
                onChange={(e) =>
                  void updateSettings({
                    proxyMode: e.target.value as "system" | "custom" | "direct",
                  })
                }
                className="rounded-lg border border-white/10 bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-100 outline-none"
              >
                <option value="system">跟随系统代理</option>
                <option value="custom">手动指定端口</option>
                <option value="direct">直连（绕过代理）</option>
              </select>
              <button
                type="button"
                onClick={() => void refreshProxyStatus()}
                className="rounded-lg p-1.5 text-zinc-400 hover:bg-white/[0.06] hover:text-white"
                title="刷新系统代理状态"
              >
                <RefreshCw className="h-3.5 w-3.5" />
              </button>
            </div>
          }
        />

        {settings.proxyMode === "custom" && (
          <SettingsRow
            label="代理地址"
            desc="支持 HTTP 或混合代理端口（如 http://127.0.0.1:7897）"
            right={
              <input
                type="text"
                placeholder="http://127.0.0.1:7897"
                value={settings.customProxyUrl}
                onChange={(e) =>
                  void updateSettings({ customProxyUrl: e.target.value })
                }
                className="w-48 rounded-lg border border-white/10 bg-black/40 px-2.5 py-1.5 text-xs text-white outline-none focus:border-white/30"
              />
            }
          />
        )}

        <SettingsRow
          label="预读缓冲容量"
          desc="增大内存环形缓冲可提升 4K 高码率视频拖动响应"
          right={
            <select
              value={settings.bufferSizeMb}
              onChange={(e) =>
                void updateSettings({ bufferSizeMb: Number(e.target.value) })
              }
              className="rounded-lg border border-white/10 bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-100 outline-none"
            >
              <option value={128}>128 MB</option>
              <option value={256}>256 MB</option>
              <option value={512}>512 MB</option>
            </select>
          }
        />
      </SettingsGroup>

      {/* 画面 */}
      <SettingsGroup title="画面">
        <SettingsRow
          label="HDR 色彩输出"
          desc={`显示器状态：${monitorHdr.colorSpaceLabel}`}
          right={
            <select
              value={settings.hdrMode}
              onChange={(e) =>
                void updateSettings({
                  hdrMode: e.target.value as
                    | "auto"
                    | "passthrough"
                    | "tonemap_sdr",
                })
              }
              className="rounded-lg border border-white/10 bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-100 outline-none"
            >
              <option value="auto">自动（依据显示器 HDR 状态）</option>
              <option value="passthrough">始终 HDR10 直通</option>
              <option value="tonemap_sdr">映射至 SDR</option>
            </select>
          }
        />

        <SettingsRow
          label="硬件解码"
          desc="D3D11VA 在 Windows 11 下具备最佳 10-bit 色彩兼容性"
          right={
            <select
              value={settings.hwdecMode}
              onChange={(e) =>
                void updateSettings({
                  hwdecMode: e.target.value as
                    | "d3d11va"
                    | "nvdec"
                    | "auto-safe",
                })
              }
              className="rounded-lg border border-white/10 bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-100 outline-none"
            >
              <option value="d3d11va">D3D11VA</option>
              <option value="nvdec">NVDEC</option>
              <option value="auto-safe">自动</option>
            </select>
          }
        />
      </SettingsGroup>

      {/* 音频 */}
      <SettingsGroup title="音频">
        <SettingsRow
          label="HDMI 源码独占透传"
          desc="通过 WASAPI 独占模式向功放或回音壁输出 TrueHD / DTS-HD 源码"
          right={
            <ToggleSwitch
              checked={settings.audioExclusivePassthrough}
              onChange={(v) =>
                void updateSettings({ audioExclusivePassthrough: v })
              }
            />
          }
        />

        <SettingsRow
          label="夜间人声增强"
          desc="压缩大动态音效落差，突出人声对白清晰度"
          right={
            <ToggleSwitch
              disabled={settings.audioExclusivePassthrough}
              checked={settings.audioNightMode}
              onChange={(v) => void updateSettings({ audioNightMode: v })}
            />
          }
        />
      </SettingsGroup>

      {/* 播放 */}
      <SettingsGroup title="播放">
        <SettingsRow
          label="跳过片头"
          desc="优先读取章节标记，也可在剧集详情页设定固定时长"
          right={
            <select
              value={settings.skipIntroMode}
              onChange={(e) =>
                void updateSettings({
                  skipIntroMode: e.target.value as "auto" | "button" | "off",
                })
              }
              className="rounded-lg border border-white/10 bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-100 outline-none"
            >
              <option value="button">显示跳过按钮</option>
              <option value="auto">自动跳过</option>
              <option value="off">关闭</option>
            </select>
          }
        />

        <SettingsRow
          label="长按右方向键倍速"
          desc="播放时按住 → 临时加速，松开恢复原速"
          right={
            <select
              value={settings.holdSpeedMultiplier}
              onChange={(e) =>
                void updateSettings({
                  holdSpeedMultiplier: Number(e.target.value),
                })
              }
              className="rounded-lg border border-white/10 bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-100 outline-none"
            >
              <option value={2.0}>2.0×</option>
              <option value={2.5}>2.5×</option>
              <option value={3.0}>3.0×</option>
            </select>
          }
        />
      </SettingsGroup>

      {/* 字幕与外部刮削 */}
      <SettingsGroup title="字幕、刮削与存储">
        <SettingsRow
          label="HDR 字幕峰值亮度"
          desc="压制 HDR10 直通下内封字幕与 PGS 图形字幕的高亮刺眼感"
          right={
            <select
              value={settings.hdrSubtitlePeakNits}
              onChange={(e) =>
                void updateSettings({
                  hdrSubtitlePeakNits: Number(e.target.value),
                })
              }
              className="rounded-lg border border-white/10 bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-100 outline-none"
            >
              <option value={80}>80 nits（暗房柔和）</option>
              <option value={120}>120 nits（影院舒适）</option>
              <option value={150}>150 nits（推荐均衡）</option>
              <option value={203}>203 nits（ITU 参考白）</option>
              <option value={300}>300 nits（高亮）</option>
            </select>
          }
        />

        <SettingsRow
          label="HDR 图形字幕灰阶柔化"
          desc="对蓝光原盘 PGS (.sup) 图形字幕启用亮度钳制与色彩去饱和"
          right={
            <ToggleSwitch
              checked={settings.pgsHdrGrayDimming}
              onChange={(v) => void updateSettings({ pgsHdrGrayDimming: v })}
            />
          }
        />

        <SettingsRow
          label="全局字幕缩放"
          desc="同时作用于文本字幕与图形字幕显示比例"
          right={
            <select
              value={settings.subtitleScale}
              onChange={(e) =>
                void updateSettings({
                  subtitleScale: Number(e.target.value),
                })
              }
              className="rounded-lg border border-white/10 bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-100 outline-none"
            >
              <option value={0.8}>80%</option>
              <option value={0.9}>90%</option>
              <option value={1.0}>100%</option>
              <option value={1.15}>115%</option>
              <option value={1.3}>130%</option>
            </select>
          }
        />

        <SettingsRow
          label="TMDB API Key / Token"
          desc="用于 WebDAV 与本地/SMB 挂载目录自动刮削高清海报与中文简介"
          right={
            <input
              type="password"
              placeholder="选填 v3 Key 或 v4 Token"
              value={settings.tmdbApiKey ?? ""}
              onChange={(e) =>
                void updateSettings({
                  tmdbApiKey: e.target.value.trim() || null,
                })
              }
              className="w-48 rounded-lg border border-white/10 bg-black/40 px-2.5 py-1.5 text-xs text-white placeholder-zinc-600 outline-none focus:border-white/30"
            />
          }
        />

        <SettingsRow
          label="Assrt 字幕 Token"
          desc="可选，配置后可在播放页额外按关键词搜索射手网（伪）字幕库"
          right={
            <input
              type="password"
              placeholder="选填"
              value={settings.assrtApiToken ?? ""}
              onChange={(e) =>
                void updateSettings({
                  assrtApiToken: e.target.value.trim() || null,
                })
              }
              className="w-44 rounded-lg border border-white/10 bg-black/40 px-2.5 py-1.5 text-xs text-white placeholder-zinc-600 outline-none focus:border-white/30"
            />
          }
        />

        <SettingsRow
          label="图片与字幕缓存"
          desc={`已占用 ${formatBytes(cacheSizeBytes)} · 播放内核 ${
            mpvAvailable ? "已就绪" : "未加载"
          }`}
          right={
            <button
              type="button"
              onClick={() => void clearCache()}
              className="rounded-lg border border-white/10 bg-white/[0.04] px-3 py-1.5 text-xs text-zinc-300 transition-colors hover:bg-white/[0.1] hover:text-white"
            >
              清除缓存
            </button>
          }
        />
      </SettingsGroup>

      {/* 快捷键 */}
      <SettingsGroup title="快捷键">
        <div className="grid grid-cols-2 gap-x-8 gap-y-2.5 px-4 py-3.5 text-xs">
          <ShortcutRow label="播放 / 暂停" keys="Space" />
          <ShortcutRow label="全屏" keys="F / 双击" />
          <ShortcutRow label="快退 / 快进 5 秒" keys="← / →" />
          <ShortcutRow label="临时倍速快进" keys="长按 →" />
          <ShortcutRow label="音量调节" keys="↑ / ↓ / 滚轮" />
          <ShortcutRow label="静音" keys="M" />
          <ShortcutRow label="常驻倍速步进" keys="[ / ]" />
          <ShortcutRow label="逐帧进退" keys=", / ." />
          <ShortcutRow label="字幕延迟微调" keys="Z / X" />
          <ShortcutRow label="选集抽屉" keys="E" />
          <ShortcutRow label="弹幕开关" keys="D" />
          <ShortcutRow label="播放信息面板" keys="Tab / I" />
        </div>
      </SettingsGroup>
    </div>
  );
};

const SettingsGroup: React.FC<{
  title: string;
  children: React.ReactNode;
}> = ({ title, children }) => (
  <section>
    <h2 className="mb-2 px-1 text-xs font-medium text-zinc-500">{title}</h2>
    <div className="divide-y divide-white/[0.05] overflow-hidden rounded-xl border border-white/[0.06] bg-[#121217]">
      {children}
    </div>
  </section>
);

const SettingsRow: React.FC<{
  label: string;
  desc?: string;
  right: React.ReactNode;
}> = ({ label, desc, right }) => (
  <div className="flex items-center justify-between gap-6 px-4 py-3.5">
    <div className="min-w-0">
      <div className="text-[13px] font-medium text-zinc-100">{label}</div>
      {desc && <div className="mt-0.5 text-[11.5px] text-zinc-500">{desc}</div>}
    </div>
    <div className="flex-shrink-0">{right}</div>
  </div>
);

const ToggleSwitch: React.FC<{
  checked: boolean;
  disabled?: boolean;
  onChange: (next: boolean) => void;
}> = ({ checked, disabled, onChange }) => (
  <button
    type="button"
    role="switch"
    aria-checked={checked}
    disabled={disabled}
    onClick={() => onChange(!checked)}
    className={`relative inline-flex h-5 w-9 items-center rounded-full transition-colors duration-200 disabled:opacity-35 ${
      checked ? "bg-white" : "bg-white/15"
    }`}
  >
    <span
      className={`inline-block h-3.5 w-3.5 transform rounded-full transition-transform duration-200 ${
        checked ? "translate-x-4.5 bg-zinc-950" : "translate-x-1 bg-zinc-300"
      }`}
    />
  </button>
);

const ShortcutRow: React.FC<{ label: string; keys: string }> = ({
  label,
  keys,
}) => (
  <div className="flex items-center justify-between">
    <span className="text-zinc-400">{label}</span>
    <kbd className="rounded bg-white/[0.07] px-2 py-0.5 text-[11px] font-medium text-zinc-200">
      {keys}
    </kbd>
  </div>
);
