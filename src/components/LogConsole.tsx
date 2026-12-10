import React, { useEffect, useRef } from "react";
import { Trash2 } from "lucide-react";
import { LogEntry } from "../lib/tauri";

interface Props {
  logs: LogEntry[];
  onClear: () => void;
}

const LEVEL_CLASS: Record<string, string> = {
  muted: "text-slate-400 dark:text-slate-500",
  info: "text-slate-700 dark:text-slate-200",
  ok: "text-emerald-600 dark:text-emerald-400 font-medium",
  warn: "text-amber-600 dark:text-amber-400",
  err: "text-rose-600 dark:text-rose-400 font-semibold",
};

export const LogConsole: React.FC<Props> = ({ logs, onClear }) => {
  const bottomRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [logs.length]);

  return (
    <div className="flex flex-col h-full rounded-xl border border-[var(--border-color)] bg-[var(--bg-input)] overflow-hidden">
      <div className="flex items-center justify-between px-3.5 py-2 border-b border-[var(--border-color)] bg-[var(--bg-card)]">
        <span className="text-xs font-semibold uppercase tracking-wider text-[var(--text-muted)]">
          Log de Processamento ({logs.length} eventos)
        </span>
        <button
          onClick={onClear}
          className="inline-flex items-center gap-1.5 px-2.5 py-1 text-xs rounded-md border border-[var(--border-color)] text-[var(--text-muted)] hover:text-[var(--text-primary)] transition cursor-pointer"
        >
          <Trash2 className="w-3.5 h-3.5" />
          Limpar
        </button>
      </div>
      <div className="flex-1 overflow-y-auto p-4 font-mono text-xs leading-relaxed whitespace-pre-wrap">
        {logs.length === 0 ? (
          <div className="text-[var(--text-muted)] italic">
            Selecione uma pasta de imagens e clique em "Carregar Artes" para iniciar...
          </div>
        ) : (
          logs.map((entry, idx) => (
            <span key={idx} className={LEVEL_CLASS[entry.level] ?? LEVEL_CLASS.info}>
              {entry.text}
            </span>
          ))
        )}
        <div ref={bottomRef} />
      </div>
    </div>
  );
};
