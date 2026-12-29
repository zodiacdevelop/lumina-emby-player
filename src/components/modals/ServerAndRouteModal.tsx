import React, { useEffect, useState } from "react";
import { Check, Loader2, Plus, Trash2, X } from "lucide-react";
import { useShallow } from "zustand/react/shallow";
import { useAppStore } from "../../stores/useAppStore";
import { IS_MACOS } from "../../utils/platform";
import type { ClientIdentityConfig, RoutePingResult } from "../../types/emby";

export const AddServerModal: React.FC = () => {
  const { showAddServerModal, setShowAddServerModal, loginServer } =
    useAppStore(
      useShallow((s) => ({
        showAddServerModal: s.showAddServerModal,
        setShowAddServerModal: s.setShowAddServerModal,
        loginServer: s.loginServer,
      }))
    );

  const [name, setName] = useState("");
  const [serverType, setServerType] = useState<"auto" | "emby" | "jellyfin">(
    "auto"
  );
  const [primaryUrl, setPrimaryUrl] = useState("");
  const [extraRoutes, setExtraRoutes] = useState<
    { label: string; url: string }[]
  >([]);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [preset, setPreset] = useState<ClientIdentityConfig["preset"]>("infuse");
  const [customClient, setCustomClient] = useState("Infuse");
  const [customUserAgent, setCustomUserAgent] = useState(
    "Infuse-Direct/8.0.6 (Macintosh; Mac OS X 15_2)"
  );
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!showAddServerModal) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        setShowAddServerModal(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [showAddServerModal, setShowAddServerModal]);

  if (!showAddServerModal) return null;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!primaryUrl.trim() || !username.trim()) {
      setError("请输入服务器地址与用户名");
      return;
    }
    setSubmitting(true);
    setError(null);
    try {
      await loginServer({
        name: name.trim(),
        primaryUrl: primaryUrl.trim(),
        serverType,
        extraRoutes,
        username: username.trim(),
        password,
        identity: {
          preset,
          customClient: preset === "custom" ? customClient : null,
          customDevice:
            preset === "custom" ? (IS_MACOS ? "Mac" : "Windows 11") : null,
          customVersion: preset === "custom" ? "8.0.6" : null,
          customUserAgent: preset === "custom" ? customUserAgent : null,
        },
      });
      setName("");
      setPrimaryUrl("");
      setExtraRoutes([]);
      setUsername("");
      setPassword("");
    } catch (err) {
      setError(String(err));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm">
      <div className="surface-modal relative w-full max-w-md rounded-2xl p-6">
        <button
          type="button"
          onClick={() => setShowAddServerModal(false)}
          className="absolute right-4 top-4 rounded-lg p-1.5 text-zinc-500 transition-colors hover:bg-white/[0.06] hover:text-zinc-200"
        >
          <X className="h-4 w-4" />
        </button>

        <h2 className="text-base font-semibold text-white">添加媒体服务器</h2>
        <p className="mt-1 text-xs text-zinc-400">
          支持 Emby 与 Jellyfin 服务端免转码直连
        </p>

        <form onSubmit={handleSubmit} className="mt-5 space-y-3.5">
          <div>
            <div className="mb-1.5 text-xs text-zinc-400">服务端类型</div>
            <div className="grid grid-cols-3 gap-1 rounded-xl bg-black/40 p-1">
              {(
                [
                  { id: "auto", label: "自动识别" },
                  { id: "emby", label: "Emby" },
                  { id: "jellyfin", label: "Jellyfin" },
                ] as const
              ).map((opt) => (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => setServerType(opt.id)}
                  className={`rounded-lg py-1.5 text-[11.5px] font-medium transition-colors ${
                    serverType === opt.id
                      ? "bg-white/15 text-white"
                      : "text-zinc-500 hover:text-zinc-300"
                  }`}
                >
                  {opt.label}
                </button>
              ))}
            </div>
          </div>
          <div>
            <label className="mb-1.5 block text-xs text-zinc-400">
              服务器地址
            </label>
            <input
              type="text"
              placeholder="https://emby.example.com:443"
              value={primaryUrl}
              onChange={(e) => setPrimaryUrl(e.target.value)}
              className="w-full rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-xs text-white placeholder-zinc-600 outline-none transition-colors focus:border-white/30"
            />
          </div>

          <div className="grid grid-cols-2 gap-3">
            <div>
              <label className="mb-1.5 block text-xs text-zinc-400">
                用户名
              </label>
              <input
                type="text"
                placeholder="账号"
                value={username}
                onChange={(e) => setUsername(e.target.value)}
                className="w-full rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-xs text-white placeholder-zinc-600 outline-none transition-colors focus:border-white/30"
              />
            </div>
            <div>
              <label className="mb-1.5 block text-xs text-zinc-400">密码</label>
              <input
                type="password"
                placeholder="选填"
                value={password}
                onChange={(e) => setPassword(e.target.value)}
                className="w-full rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-xs text-white placeholder-zinc-600 outline-none transition-colors focus:border-white/30"
              />
            </div>
          </div>

          <div>
            <label className="mb-1.5 block text-xs text-zinc-400">
              显示名称（可选）
            </label>
            <input
              type="text"
              placeholder="留空则自动读取服务器名称"
              value={name}
              onChange={(e) => setName(e.target.value)}
              className="w-full rounded-lg border border-white/10 bg-black/35 px-3 py-2 text-xs text-white placeholder-zinc-600 outline-none transition-colors focus:border-white/30"
            />
          </div>

          {/* Optional Backup Routes */}
          <div>
            <div className="flex items-center justify-between">
              <span className="text-xs text-zinc-400">备用线路</span>
              <button
                type="button"
                onClick={() =>
                  setExtraRoutes([...extraRoutes, { label: "", url: "" }])
                }
                className="inline-flex items-center gap-1 text-xs text-zinc-300 hover:text-white"
              >
                <Plus className="h-3 w-3" /> 添加
              </button>
            </div>
            {extraRoutes.map((route, idx) => (
              <div key={idx} className="mt-2 flex items-center gap-2">
                <input
                  type="text"
                  placeholder="备注"
                  value={route.label}
                  onChange={(e) => {
                    const next = [...extraRoutes];
                    next[idx].label = e.target.value;
                    setExtraRoutes(next);
                  }}
                  className="w-24 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-xs text-white outline-none focus:border-white/30"
                />
                <input
                  type="text"
                  placeholder="https://line2.example.com"
                  value={route.url}
                  onChange={(e) => {
                    const next = [...extraRoutes];
                    next[idx].url = e.target.value;
                    setExtraRoutes(next);
                  }}
                  className="flex-1 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-xs text-white outline-none focus:border-white/30"
                />
                <button
                  type="button"
                  onClick={() =>
                    setExtraRoutes(extraRoutes.filter((_, i) => i !== idx))
                  }
                  className="p-1 text-zinc-500 hover:text-zinc-300"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            ))}
          </div>

          {/* Client Identity Segmented Control */}
          <div>
            <div className="mb-1.5 text-xs text-zinc-400">客户端标识</div>
            <div className="grid grid-cols-4 gap-1 rounded-xl bg-black/40 p-1">
              {(
                [
                  { id: "infuse", label: "Infuse" },
                  { id: "lumina", label: "默认" },
                  { id: "hills", label: "Hills" },
                  { id: "custom", label: "自定义" },
                ] as const
              ).map((opt) => (
                <button
                  key={opt.id}
                  type="button"
                  onClick={() => setPreset(opt.id)}
                  className={`rounded-lg py-1.5 text-[11.5px] font-medium transition-colors ${
                    preset === opt.id
                      ? "bg-white/15 text-white"
                      : "text-zinc-500 hover:text-zinc-300"
                  }`}
                >
                  {opt.label}
                </button>
              ))}
            </div>

            {preset === "custom" && (
              <div className="mt-2 grid grid-cols-2 gap-2">
                <input
                  type="text"
                  placeholder="Client"
                  value={customClient}
                  onChange={(e) => setCustomClient(e.target.value)}
                  className="rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-xs text-white outline-none"
                />
                <input
                  type="text"
                  placeholder="User-Agent"
                  value={customUserAgent}
                  onChange={(e) => setCustomUserAgent(e.target.value)}
                  className="rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-xs text-white outline-none"
                />
              </div>
            )}
          </div>

          {error && (
            <div className="rounded-lg border border-rose-500/25 bg-rose-500/10 px-3 py-2 text-xs text-rose-300">
              {error}
            </div>
          )}

          <div className="flex items-center justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={() => setShowAddServerModal(false)}
              className="rounded-lg px-3.5 py-2 text-xs font-medium text-zinc-400 hover:bg-white/5 hover:text-white"
            >
              取消
            </button>
            <button
              type="submit"
              disabled={submitting}
              className="inline-flex items-center gap-2 rounded-lg bg-white px-5 py-2 text-xs font-semibold text-zinc-950 transition-colors hover:bg-zinc-200 disabled:opacity-50"
            >
              {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              <span>{submitting ? "连接中..." : "连接"}</span>
            </button>
          </div>
        </form>
      </div>
    </div>
  );
};

export const RouteSwitcherModal: React.FC = () => {
  const {
    showRouteSwitcherModal,
    servers,
    activeServerId,
    setShowRouteSwitcherModal,
    pingRoutes,
    switchRoute,
    addRoute,
    removeServer,
    updateServerIdentity,
  } = useAppStore(
    useShallow((s) => ({
      showRouteSwitcherModal: s.showRouteSwitcherModal,
      servers: s.servers,
      activeServerId: s.activeServerId,
      setShowRouteSwitcherModal: s.setShowRouteSwitcherModal,
      pingRoutes: s.pingRoutes,
      switchRoute: s.switchRoute,
      addRoute: s.addRoute,
      removeServer: s.removeServer,
      updateServerIdentity: s.updateServerIdentity,
    }))
  );

  const server = servers.find((s) => s.id === activeServerId);
  const [testing, setTesting] = useState(false);
  const [pingMap, setPingMap] = useState<Record<string, RoutePingResult>>({});
  const [newLabel, setNewLabel] = useState("");
  const [newUrl, setNewUrl] = useState("");

  useEffect(() => {
    if (!showRouteSwitcherModal) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        setShowRouteSwitcherModal(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [showRouteSwitcherModal, setShowRouteSwitcherModal]);

  useEffect(() => {
    if (showRouteSwitcherModal && server) {
      setTesting(true);
      void pingRoutes(server.id)
        .then((res) => {
          const map: Record<string, RoutePingResult> = {};
          res.forEach((r) => {
            map[r.routeId] = r;
          });
          setPingMap(map);
        })
        .finally(() => setTesting(false));
    }
  }, [showRouteSwitcherModal, server?.id]);

  if (!showRouteSwitcherModal || !server) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm">
      <div className="surface-modal relative w-full max-w-md rounded-2xl p-6">
        <button
          type="button"
          onClick={() => setShowRouteSwitcherModal(false)}
          className="absolute right-4 top-4 rounded-lg p-1.5 text-zinc-500 hover:bg-white/[0.06] hover:text-zinc-200"
        >
          <X className="h-4 w-4" />
        </button>

        <h3 className="text-base font-semibold text-white">{server.name}</h3>
        <p className="mt-0.5 text-xs text-zinc-400">账号：{server.username}</p>

        {/* Routes List */}
        <div className="mt-4 space-y-1.5">
          <div className="mb-1 flex items-center justify-between text-xs text-zinc-400">
            <span>可用线路</span>
            <button
              type="button"
              disabled={testing}
              onClick={() => {
                setTesting(true);
                void pingRoutes(server.id)
                  .then((res) => {
                    const m: Record<string, RoutePingResult> = {};
                    res.forEach((r) => (m[r.routeId] = r));
                    setPingMap(m);
                  })
                  .finally(() => setTesting(false));
              }}
              className="text-zinc-300 hover:text-white"
            >
              {testing ? "测速中..." : "重新测速"}
            </button>
          </div>

          {server.routes.map((route) => {
            const isCurrent = route.id === server.activeRouteId;
            const ping = pingMap[route.id];
            const ms = ping?.latencyMs ?? route.lastPingMs;

            return (
              <button
                key={route.id}
                type="button"
                onClick={() => void switchRoute(server.id, route.id)}
                className={`flex w-full items-center justify-between rounded-xl border px-3.5 py-2.5 text-left transition-colors ${
                  isCurrent
                    ? "border-white/25 bg-white/[0.08] text-white"
                    : "border-white/[0.06] bg-black/25 text-zinc-300 hover:bg-white/[0.05]"
                }`}
              >
                <div className="min-w-0 flex-1 pr-3">
                  <div className="flex items-center gap-2 text-xs font-medium">
                    <span>{route.label}</span>
                    {isCurrent && <Check className="h-3.5 w-3.5 text-white" />}
                  </div>
                  <div className="mt-0.5 truncate text-[11px] text-zinc-500">
                    {route.url}
                  </div>
                </div>

                <div className="text-right text-xs tabular-nums">
                  {testing && !ping ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin text-zinc-500" />
                  ) : ms != null ? (
                    <span
                      className={
                        ms < 150
                          ? "text-emerald-400"
                          : ms < 350
                          ? "text-amber-400"
                          : "text-rose-400"
                      }
                    >
                      {ms} ms
                    </span>
                  ) : (
                    <span className="text-zinc-500">
                      {ping?.statusText ?? "-"}
                    </span>
                  )}
                </div>
              </button>
            );
          })}
        </div>

        {/* Add Route */}
        <div className="mt-4 flex items-center gap-2">
          <input
            type="text"
            placeholder="线路名称"
            value={newLabel}
            onChange={(e) => setNewLabel(e.target.value)}
            className="w-24 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-xs text-white outline-none"
          />
          <input
            type="text"
            placeholder="新增线路 URL"
            value={newUrl}
            onChange={(e) => setNewUrl(e.target.value)}
            className="flex-1 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-xs text-white outline-none"
          />
          <button
            type="button"
            onClick={() => {
              if (newUrl.trim()) {
                void addRoute(server.id, newLabel, newUrl);
                setNewLabel("");
                setNewUrl("");
              }
            }}
            className="rounded-lg bg-white/12 px-3 py-1.5 text-xs font-medium text-white hover:bg-white/20"
          >
            添加
          </button>
        </div>

        {/* Footer */}
        <div className="mt-5 flex items-center justify-between border-t border-white/[0.06] pt-4 text-xs">
          <div className="flex items-center gap-2">
            <span className="text-zinc-400">标识</span>
            <select
              value={server.identity.preset}
              onChange={(e) =>
                void updateServerIdentity(server.id, {
                  ...server.identity,
                  preset: e.target.value as ClientIdentityConfig["preset"],
                })
              }
              className="rounded-lg border border-white/10 bg-zinc-900 px-2 py-1 text-xs text-zinc-200 outline-none"
            >
              <option value="infuse">Infuse</option>
              <option value="lumina">默认</option>
              <option value="hills">Hills</option>
              <option value="emby_theater">Emby Theater</option>
              <option value="custom">自定义</option>
            </select>
          </div>

          <button
            type="button"
            onClick={() => {
              void removeServer(server.id);
              setShowRouteSwitcherModal(false);
            }}
            className="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-zinc-400 transition-colors hover:bg-rose-500/15 hover:text-rose-400"
          >
            <Trash2 className="h-3.5 w-3.5" /> 删除服务器
          </button>
        </div>
      </div>
    </div>
  );
};
