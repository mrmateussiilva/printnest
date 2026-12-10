import React, { useEffect, useState } from "react";
import { Activity, Cpu, MemoryStick } from "lucide-react";
import { getSystemMetrics, SystemMetricsDto } from "../lib/tauri";

export const ResourceMonitor: React.FC = () => {
  const [metrics, setMetrics] = useState<SystemMetricsDto | null>(null);
  const [pulse, setPulse] = useState(false);

  useEffect(() => {
    let alive = true;
    const poll = async () => {
      try {
        const data = await getSystemMetrics();
        if (!alive) return;
        setMetrics(data);
        setPulse((p) => !p);
      } catch {
        // Ignora erro transitório fora do Tauri
      }
    };

    poll();
    const id = window.setInterval(poll, 1500);
    return () => {
      alive = false;
      window.clearInterval(id);
    };
  }, []);

  if (!metrics) return null;

  const isWorking = metrics.activeThreads > 0;
  const cpuColor =
    metrics.cpuPct >= 85
      ? "text-rose-500"
      : metrics.cpuPct >= 55
      ? "text-amber-500"
      : "text-emerald-500";

  return (
    <div
      title={`RAM Sistema: ${metrics.sysRamUsedGb} / ${metrics.sysRamTotalGb} GB | Imagens em RAM: ${metrics.loadedImages} | Pulso ativo (backend respondendo)`}
      className="inline-flex items-center gap-3 px-3 py-1.5 rounded-xl border border-[var(--border-color)] bg-[var(--bg-input)] text-[11px] font-mono select-none"
    >
      {/* Heartbeat indicator */}
      <span className="inline-flex items-center gap-1.5" title="Backend Rust respondendo">
        <span
          className={`w-2 h-2 rounded-full transition-opacity duration-300 ${
            isWorking
              ? "bg-[var(--accent)] animate-pulse"
              : "bg-emerald-500"
          } ${pulse ? "opacity-100" : "opacity-55"}`}
        />
        <span className="text-[var(--text-muted)] font-sans text-[10px] font-semibold uppercase">
          {isWorking ? "Ativo" : "OK"}
        </span>
      </span>

      <span className="w-px h-3.5 bg-[var(--border-color)]" />

      {/* CPU */}
      <span className="inline-flex items-center gap-1">
        <Cpu className={`w-3.5 h-3.5 ${cpuColor}`} />
        <span className="text-[var(--text-muted)]">CPU</span>
        <strong className={cpuColor}>{metrics.cpuPct.toFixed(0)}%</strong>
      </span>

      <span className="w-px h-3.5 bg-[var(--border-color)]" />

      {/* RAM App */}
      <span className="inline-flex items-center gap-1">
        <MemoryStick className="w-3.5 h-3.5 text-sky-500" />
        <span className="text-[var(--text-muted)]">RAM</span>
        <strong className="text-[var(--text-primary)]">
          {metrics.appRamMb} MB
        </strong>
      </span>

      <span className="w-px h-3.5 bg-[var(--border-color)]" />

      {/* Threads */}
      <span className="inline-flex items-center gap-1">
        <Activity
          className={`w-3.5 h-3.5 ${
            isWorking ? "text-[var(--accent)]" : "text-[var(--text-muted)]"
          }`}
        />
        <strong
          className={
            isWorking ? "text-[var(--accent)]" : "text-[var(--text-primary)]"
          }
        >
          {metrics.activeThreads}/{metrics.totalThreads}
        </strong>
        <span className="text-[var(--text-muted)]">thr</span>
      </span>
    </div>
  );
};
