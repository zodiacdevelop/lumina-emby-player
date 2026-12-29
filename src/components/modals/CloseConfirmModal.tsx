import React, { useEffect, useState } from "react";
import { Minimize2, Power, X } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../../stores/useAppStore";
import { IS_MACOS } from "../../utils/platform";

export const CloseConfirmModal: React.FC = () => {
  const {
    showCloseConfirmModal,
    setShowCloseConfirmModal,
    hideToTray,
    confirmQuitApp,
  } = useAppStore(
    useShallow((s) => ({
      showCloseConfirmModal: s.showCloseConfirmModal,
      setShowCloseConfirmModal: s.setShowCloseConfirmModal,
      hideToTray: s.hideToTray,
      confirmQuitApp: s.confirmQuitApp,
    }))
  );

  const [rememberChoice, setRememberChoice] = useState(false);

  useEffect(() => {
    if (!showCloseConfirmModal) return;
    setRememberChoice(false);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setShowCloseConfirmModal(false);
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [showCloseConfirmModal, setShowCloseConfirmModal]);

  if (!showCloseConfirmModal) return null;

  return (
    <div
      onClick={() => setShowCloseConfirmModal(false)}
      className="fixed inset-0 z-[75] flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="surface-modal relative w-full max-w-sm rounded-2xl p-5 text-xs"
      >
        <button
          type="button"
          onClick={() => setShowCloseConfirmModal(false)}
          className="absolute right-3.5 top-3.5 rounded-lg p-1.5 text-zinc-500 transition-colors hover:bg-white/[0.06] hover:text-zinc-200"
        >
          <X className="h-4 w-4" />
        </button>

        <h2 className="text-[15px] font-semibold text-white">关闭 Lumina</h2>
        <p className="mt-1.5 leading-relaxed text-zinc-400">
          {IS_MACOS
            ? "隐藏窗口后应用可在程序坞 (Dock) 与菜单栏保持待命，点击图标即可随时恢复；也可随时在「设置 → 常规与窗口」中更改默认行为。"
            : "将窗口最小化至系统托盘可在后台保持待命，点击托盘图标即可随时恢复；也可随时在「设置 → 常规与窗口」中更改默认行为。"}
        </p>

        <label className="mt-4 flex cursor-pointer items-center gap-2 select-none text-zinc-300">
          <input
            type="checkbox"
            checked={rememberChoice}
            onChange={(e) => setRememberChoice(e.target.checked)}
            className="h-3.5 w-3.5 rounded border-white/20 bg-black/50 accent-white"
          />
          <span>记住我的选择，下次不再询问</span>
        </label>

        <div className="mt-5 flex items-center justify-end gap-2">
          <button
            type="button"
            onClick={() => setShowCloseConfirmModal(false)}
            className="rounded-lg px-3 py-2 font-medium text-zinc-400 transition-colors hover:bg-white/[0.05] hover:text-white"
          >
            取消
          </button>
          <button
            type="button"
            onClick={() => {
              void hideToTray(rememberChoice);
              setRememberChoice(false);
            }}
            className="inline-flex items-center gap-1.5 rounded-lg border border-white/12 bg-white/[0.07] px-3.5 py-2 font-medium text-zinc-100 transition-colors hover:bg-white/[0.14]"
          >
            <Minimize2 className="h-3.5 w-3.5" />
            <span>{IS_MACOS ? "后台待命" : "最小化到托盘"}</span>
          </button>
          <button
            type="button"
            onClick={() => {
              void confirmQuitApp(rememberChoice);
            }}
            className="inline-flex items-center gap-1.5 rounded-lg bg-white px-4 py-2 font-semibold text-zinc-950 transition-colors hover:bg-zinc-200"
          >
            <Power className="h-3.5 w-3.5" />
            <span>直接退出</span>
          </button>
        </div>
      </div>
    </div>
  );
};
