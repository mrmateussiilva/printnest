import React, { useEffect, useState } from "react";
import { Brain, Layers, Moon, Sun, Zap } from "lucide-react";
import { RollPackerScreen } from "./screens/RollPackerScreen";
import { ClassifierManagerScreen } from "./screens/ClassifierManagerScreen";
import { UpdateNotice } from "./components/UpdateNotice";
import { ResourceMonitor } from "./components/ResourceMonitor";

export default function App() {
  const [dark, setDark] = useState(true);
  const [status, setStatus] = useState("Pronto");
  const [activeScreen, setActiveScreen] = useState<"packer" | "intelligence">(
    "packer"
  );

  useEffect(() => {
    const root = document.documentElement;
    if (dark) {
      root.classList.add("dark");
    } else {
      root.classList.remove("dark");
    }
  }, [dark]);

  return (
    <div className="h-screen w-screen flex flex-col p-4 gap-4 overflow-hidden">
      {/* Header */}
      <header className="flex items-center justify-between px-5 py-3 rounded-2xl border border-[var(--border-color)] bg-[var(--bg-card)] shadow-xs">
        <div className="flex items-center gap-5">
          <div className="flex items-center gap-3">
            <div className="w-9 h-9 rounded-xl bg-[var(--accent)]/15 border border-[var(--accent)]/30 flex items-center justify-center text-[var(--accent)]">
              <Zap className="w-5 h-5" />
            </div>
            <div>
              <div className="flex items-center gap-2.5">
                <h1 className="text-base font-extrabold tracking-tight">
                  PRINTNEST
                </h1>
                <span className="px-2 py-0.5 text-[10px] font-bold uppercase rounded-full bg-[var(--accent)]/15 text-[var(--accent)] border border-[var(--accent)]/30">
                  Rust + Tauri
                </span>
              </div>
              <p className="text-xs text-[var(--text-muted)]">
                Montagem inteligente de rolos e classificação visual
              </p>
            </div>
          </div>

          {/* Navegação entre Módulos */}
          <nav className="inline-flex rounded-xl border border-[var(--border-color)] bg-[var(--bg-input)] p-1 gap-1">
            <button
              onClick={() => setActiveScreen("packer")}
              className={`inline-flex items-center gap-1.5 px-3.5 py-1.5 text-xs font-semibold rounded-lg transition cursor-pointer ${
                activeScreen === "packer"
                  ? "bg-[var(--accent)] text-slate-950 shadow-xs"
                  : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              }`}
            >
              <Layers className="w-3.5 h-3.5" />
              Rolo Packer
            </button>
            <button
              onClick={() => setActiveScreen("intelligence")}
              className={`inline-flex items-center gap-1.5 px-3.5 py-1.5 text-xs font-semibold rounded-lg transition cursor-pointer ${
                activeScreen === "intelligence"
                  ? "bg-[var(--accent)] text-slate-950 shadow-xs"
                  : "text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              }`}
            >
              <Brain className="w-3.5 h-3.5" />
              Inteligência & Categorias
            </button>
          </nav>
        </div>

        <div className="flex items-center gap-2.5">
          <ResourceMonitor />
          <span className="px-3 py-1.5 text-xs font-medium rounded-full border border-[var(--border-color)] bg-[var(--bg-input)] text-[var(--text-muted)]">
            Status: <strong className="text-[var(--text-primary)]">{status}</strong>
          </span>
          <button
            onClick={() => setDark((d) => !d)}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 text-xs font-medium rounded-xl border border-[var(--border-color)] bg-[var(--bg-input)] hover:border-[var(--accent)] transition cursor-pointer"
          >
            {dark ? <Sun className="w-3.5 h-3.5 text-amber-400" /> : <Moon className="w-3.5 h-3.5" />}
            {dark ? "Modo Claro" : "Modo Escuro"}
          </button>
        </div>
      </header>

      <UpdateNotice />

      {/* Main Content — mantém Rolo Packer montado em background ao trocar de aba */}
      <div className={activeScreen === "packer" ? "flex flex-1 min-h-0" : "hidden"}>
        <RollPackerScreen onStatusChange={setStatus} />
      </div>
      {activeScreen === "intelligence" && (
        <div className="flex flex-1 min-h-0">
          <ClassifierManagerScreen onStatusChange={setStatus} />
        </div>
      )}
    </div>
  );
}
