"use client";

import { useEffect, useState, useCallback } from "react";
import dynamic from "next/dynamic";

const SshTerminal = dynamic(() => import("@/components/SshTerminal"), { ssr: false });

// ─── Types ────────────────────────────────────────────────────────────────────

interface MemInfo {
  total_gb: number;
  used_gb: number;
  used_pct: number;
}

interface DiskInfo {
  mount: string;
  total_gb: number;
  used_gb: number;
  used_pct: number;
}

interface MachineStatus {
  name: string;
  role: string;
  ip_lan: string;
  ip_tailscale?: string;
  os: string;
  online: boolean;
  uptime_secs?: number;
  cpu_load1?: number;
  cpu_temp_c?: number;
  memory?: MemInfo;
  disks: DiskInfo[];
}

interface ContainerStatus {
  name: string;
  image: string;
  state: string;
  status: string;
  cpu_pct: string;
  mem_usage: string;
  mem_pct: string;
}

interface ServiceStatus {
  name: string;
  active: boolean;
  description: string;
}

interface NetworkData {
  machines: MachineStatus[];
  docker: ContainerStatus[];
  services: ServiceStatus[];
  checked_at: string;
}

// ─── Helpers ──────────────────────────────────────────────────────────────────

function formatUptime(secs: number): string {
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d}j ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

function colorForPct(pct: number): string {
  if (pct >= 85) return "bg-red-500";
  if (pct >= 65) return "bg-yellow-500";
  return "bg-emerald-500";
}

function colorForTemp(c: number): string {
  if (c >= 80) return "text-red-400 bg-red-500/10 border-red-500/30";
  if (c >= 60) return "text-yellow-400 bg-yellow-500/10 border-yellow-500/30";
  return "text-emerald-400 bg-emerald-500/10 border-emerald-500/30";
}

function colorForLoad(load: number): string {
  if (load >= 6) return "bg-red-500";
  if (load >= 3) return "bg-yellow-500";
  return "bg-blue-500";
}

// ─── Sub-components ───────────────────────────────────────────────────────────

function GaugeBar({
  label,
  pct,
  detail,
  color,
}: {
  label: string;
  pct: number;
  detail: string;
  color: string;
}) {
  return (
    <div className="space-y-1">
      <div className="flex justify-between text-xs">
        <span className="text-gray-400">{label}</span>
        <span className="text-gray-300 font-mono">{detail}</span>
      </div>
      <div className="h-2 rounded-full bg-gray-800 overflow-hidden">
        <div
          className={`h-full rounded-full transition-all duration-700 ${color}`}
          style={{ width: `${Math.min(pct, 100)}%` }}
        />
      </div>
    </div>
  );
}

// SSH username per machine (OS-based heuristic + Windows special case)
function sshUser(m: MachineStatus): string {
  if (m.os === "Windows") return "User";
  return "raphael56";
}

interface TerminalSession {
  host: string;
  user: string;
  label: string;
}

function SshButton({
  label,
  host,
  user,
  machineName,
  onOpen,
}: {
  label: string;
  host: string;
  user: string;
  machineName: string;
  onOpen: (s: TerminalSession) => void;
}) {
  return (
    <button
      onClick={() => onOpen({ host, user, label: `${machineName} — ${label}` })}
      className="flex items-center gap-1 text-[10px] font-mono px-2 py-1 rounded-lg bg-gray-800 hover:bg-blue-600/20 hover:text-blue-400 border border-gray-700 hover:border-blue-500/40 text-gray-400 transition-all"
      title={`SSH ${user}@${host}`}
    >
      <svg className="w-3 h-3" fill="none" viewBox="0 0 24 24" stroke="currentColor" strokeWidth={2}>
        <path strokeLinecap="round" strokeLinejoin="round" d="M8 9l3 3-3 3m5 0h3M5 20h14a2 2 0 002-2V6a2 2 0 00-2-2H5a2 2 0 00-2 2v12a2 2 0 002 2z" />
      </svg>
      {label}
    </button>
  );
}

function MachineCard({ m, onSsh }: { m: MachineStatus; onSsh: (s: TerminalSession) => void }) {
  const loadPct = m.cpu_load1 != null ? Math.min((m.cpu_load1 / 8) * 100, 100) : 0;
  const user = sshUser(m);

  return (
    <div
      className={`rounded-2xl border bg-gray-900 p-5 space-y-4 transition-all ${
        m.online
          ? "border-gray-800"
          : "border-red-900/50 opacity-60"
      }`}
    >
      {/* Header */}
      <div className="flex items-start justify-between gap-2">
        <div>
          <div className="flex items-center gap-2">
            <div
              className={`w-2 h-2 rounded-full shrink-0 ${
                m.online ? "bg-emerald-400 shadow-[0_0_6px_#34d399]" : "bg-red-500"
              }`}
            />
            <span className="font-semibold text-sm text-gray-100">{m.name}</span>
            <span className="text-[10px] text-gray-500 bg-gray-800 px-1.5 py-0.5 rounded">
              {m.os}
            </span>
          </div>
          <p className="text-xs text-gray-500 mt-0.5 ml-4">{m.role}</p>
        </div>
        <div className="text-right shrink-0">
          {m.uptime_secs != null && (
            <span className="text-xs text-gray-400 font-mono">
              up {formatUptime(m.uptime_secs)}
            </span>
          )}
        </div>
      </div>

      {!m.online && (
        <p className="text-xs text-red-400 text-center py-2">Hors ligne</p>
      )}

      {m.online && (
        <>
          {/* IPs + SSH buttons */}
          <div className="flex flex-wrap gap-1.5 items-center">
            <span className="text-[10px] font-mono text-gray-500 bg-gray-800 px-2 py-0.5 rounded">
              LAN {m.ip_lan}
            </span>
            {m.ip_tailscale && (
              <span className="text-[10px] font-mono text-gray-500 bg-gray-800 px-2 py-0.5 rounded">
                TS {m.ip_tailscale}
              </span>
            )}
            {/* SSH buttons */}
            <div className="flex gap-1 ml-auto">
              <SshButton
                label="LAN"
                host={m.ip_lan}
                user={user}
                machineName={m.name}
                onOpen={onSsh}
              />
              {m.ip_tailscale && (
                <SshButton
                  label="TS"
                  host={m.ip_tailscale}
                  user={user}
                  machineName={m.name}
                  onOpen={onSsh}
                />
              )}
            </div>
          </div>

          {/* Metrics */}
          <div className="space-y-3">
            {/* CPU */}
            {m.cpu_load1 != null && (
              <div className="space-y-1">
                <div className="flex justify-between text-xs">
                  <span className="text-gray-400">CPU load</span>
                  <div className="flex items-center gap-2">
                    {m.cpu_temp_c != null && (
                      <span
                        className={`text-[10px] font-mono px-1.5 py-0.5 rounded border ${colorForTemp(
                          m.cpu_temp_c
                        )}`}
                      >
                        {m.cpu_temp_c}°C
                      </span>
                    )}
                    <span className="text-gray-300 font-mono">{m.cpu_load1.toFixed(2)}</span>
                  </div>
                </div>
                <div className="h-2 rounded-full bg-gray-800 overflow-hidden">
                  <div
                    className={`h-full rounded-full transition-all duration-700 ${colorForLoad(
                      m.cpu_load1
                    )}`}
                    style={{ width: `${loadPct}%` }}
                  />
                </div>
              </div>
            )}

            {/* RAM */}
            {m.memory && (
              <GaugeBar
                label="RAM"
                pct={m.memory.used_pct}
                detail={`${m.memory.used_gb}/${m.memory.total_gb} Go · ${m.memory.used_pct}%`}
                color={colorForPct(m.memory.used_pct)}
              />
            )}

            {/* Disks */}
            {m.disks.map((d) => (
              <GaugeBar
                key={d.mount}
                label={`Disque ${d.mount}`}
                pct={d.used_pct}
                detail={`${d.used_gb}/${d.total_gb} Go · ${d.used_pct}%`}
                color={colorForPct(d.used_pct)}
              />
            ))}
          </div>
        </>
      )}
    </div>
  );
}

function DockerTable({ containers }: { containers: ContainerStatus[] }) {
  if (containers.length === 0) return null;

  return (
    <div className="rounded-2xl border border-gray-800 bg-gray-900 overflow-hidden">
      <div className="px-5 py-4 border-b border-gray-800">
        <h2 className="text-sm font-semibold text-gray-200">
          Containers Docker
          <span className="ml-2 text-xs font-normal text-gray-500">
            {containers.filter((c) => c.state === "running").length} /{" "}
            {containers.length} actifs
          </span>
        </h2>
      </div>
      <div className="overflow-x-auto">
        <table className="w-full text-xs">
          <thead>
            <tr className="border-b border-gray-800 text-gray-500">
              <th className="text-left px-4 py-2 font-medium">Nom</th>
              <th className="text-left px-4 py-2 font-medium hidden sm:table-cell">Image</th>
              <th className="text-left px-4 py-2 font-medium">État</th>
              <th className="text-right px-4 py-2 font-medium">CPU</th>
              <th className="text-right px-4 py-2 font-medium hidden md:table-cell">RAM</th>
              <th className="text-right px-4 py-2 font-medium hidden lg:table-cell">Status</th>
            </tr>
          </thead>
          <tbody>
            {containers.map((c) => (
              <tr
                key={c.name}
                className="border-b border-gray-800/50 hover:bg-gray-800/30 transition-colors"
              >
                <td className="px-4 py-2.5 font-mono text-gray-200">{c.name}</td>
                <td className="px-4 py-2.5 text-gray-500 hidden sm:table-cell truncate max-w-[160px]">
                  {c.image.split(":")[0].split("/").pop()}
                </td>
                <td className="px-4 py-2.5">
                  <span
                    className={`inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] font-medium ${
                      c.state === "running"
                        ? "bg-emerald-500/15 text-emerald-400"
                        : c.state === "exited"
                        ? "bg-gray-700/50 text-gray-400"
                        : "bg-yellow-500/15 text-yellow-400"
                    }`}
                  >
                    <span
                      className={`w-1.5 h-1.5 rounded-full ${
                        c.state === "running" ? "bg-emerald-400" : "bg-gray-500"
                      }`}
                    />
                    {c.state}
                  </span>
                </td>
                <td className="px-4 py-2.5 text-right font-mono text-gray-300">{c.cpu_pct}</td>
                <td className="px-4 py-2.5 text-right font-mono text-gray-400 hidden md:table-cell">
                  {c.mem_usage !== "—" ? c.mem_usage.split(" / ")[0] : "—"}
                </td>
                <td className="px-4 py-2.5 text-right text-gray-500 hidden lg:table-cell truncate max-w-[140px]">
                  {c.status}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function ServicesPanel({ services }: { services: ServiceStatus[] }) {
  if (services.length === 0) return null;
  return (
    <div className="rounded-2xl border border-gray-800 bg-gray-900 p-5">
      <h2 className="text-sm font-semibold text-gray-200 mb-3">Services systemd</h2>
      <div className="space-y-2">
        {services.map((s) => (
          <div key={s.name} className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <div
                className={`w-2 h-2 rounded-full ${
                  s.active ? "bg-emerald-400 shadow-[0_0_6px_#34d399]" : "bg-red-500"
                }`}
              />
              <span className="text-sm font-mono text-gray-200">{s.name}.service</span>
              <span className="text-xs text-gray-500">{s.description}</span>
            </div>
            <span
              className={`text-xs px-2 py-0.5 rounded-full ${
                s.active
                  ? "bg-emerald-500/15 text-emerald-400"
                  : "bg-red-500/15 text-red-400"
              }`}
            >
              {s.active ? "active" : "inactive"}
            </span>
          </div>
        ))}
      </div>
    </div>
  );
}

// ─── Page ─────────────────────────────────────────────────────────────────────

export default function NetworkPage() {
  const [data, setData] = useState<NetworkData | null>(null);
  const [loading, setLoading] = useState(true);
  const [countdown, setCountdown] = useState(30);
  const [error, setError] = useState(false);
  const [terminal, setTerminal] = useState<TerminalSession | null>(null);

  const fetchStatus = useCallback(async () => {
    setLoading(true);
    setError(false);
    try {
      const r = await fetch("/api/network/status");
      if (!r.ok) throw new Error();
      const d: NetworkData = await r.json();
      setData(d);
      setCountdown(30);
    } catch {
      setError(true);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    fetchStatus();
  }, [fetchStatus]);

  // Countdown + auto-refresh — pause quand un terminal est ouvert
  useEffect(() => {
    if (terminal) return;
    const tick = setInterval(() => {
      setCountdown((c) => {
        if (c <= 1) {
          fetchStatus();
          return 30;
        }
        return c - 1;
      });
    }, 1000);
    return () => clearInterval(tick);
  }, [fetchStatus, terminal]);

  const checkedAt = data?.checked_at
    ? new Date(data.checked_at).toLocaleTimeString("fr-FR", {
        hour: "2-digit",
        minute: "2-digit",
        second: "2-digit",
      })
    : null;

  return (
    <div className="p-4 sm:p-6 lg:p-8 max-w-7xl mx-auto space-y-6">
      {/* Header */}
      <div className="flex items-center justify-between">
        <div>
          <h1 className="text-2xl sm:text-3xl font-bold tracking-tight">Réseau</h1>
          <p className="text-gray-500 text-sm mt-0.5">
            Infrastructure & état des serveurs
          </p>
        </div>
        <div className="flex items-center gap-3">
          {checkedAt && (
            <span className="text-xs text-gray-600 font-mono hidden sm:block">
              {checkedAt}
            </span>
          )}
          <button
            onClick={fetchStatus}
            disabled={loading}
            className="flex items-center gap-2 px-3 py-1.5 rounded-lg bg-gray-800 hover:bg-gray-700 text-xs text-gray-300 transition-colors disabled:opacity-50"
          >
            <svg
              className={`w-3.5 h-3.5 ${loading ? "animate-spin" : ""}`}
              fill="none"
              viewBox="0 0 24 24"
              stroke="currentColor"
              strokeWidth={2}
            >
              <path
                strokeLinecap="round"
                strokeLinejoin="round"
                d="M4 4v5h.582m15.356 2A8.001 8.001 0 004.582 9m0 0H9m11 11v-5h-.581m0 0a8.003 8.003 0 01-15.357-2m15.357 2H15"
              />
            </svg>
            {loading ? "…" : `${countdown}s`}
          </button>
        </div>
      </div>

      {error && (
        <div className="rounded-xl border border-red-900/50 bg-red-500/5 px-4 py-3 text-sm text-red-400">
          Impossible de joindre le backend. Vérifier que alfred-backend est démarré.
        </div>
      )}

      {/* Machines */}
      {data && (
        <>
          <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-4">
            {data.machines.map((m) => (
              <MachineCard key={m.name} m={m} onSsh={setTerminal} />
            ))}
          </div>

          {/* Services systemd */}
          {data.services.length > 0 && (
            <ServicesPanel services={data.services} />
          )}

          {/* Docker */}
          <DockerTable containers={data.docker} />
        </>
      )}

      {loading && !data && (
        <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-4">
          {[0, 1, 2].map((i) => (
            <div
              key={i}
              className="rounded-2xl border border-gray-800 bg-gray-900 p-5 h-48 animate-pulse"
            />
          ))}
        </div>
      )}

      {/* SSH Terminal modal */}
      {terminal && (
        <SshTerminal
          host={terminal.host}
          user={terminal.user}
          label={terminal.label}
          onClose={() => setTerminal(null)}
        />
      )}
    </div>
  );
}
