import { useEffect, useState } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { check, type Update } from "@tauri-apps/plugin-updater";

export function UpdateNotice() {
  const [update, setUpdate] = useState<Update | null>(null);
  const [installing, setInstalling] = useState(false);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    if (!isTauri() || !navigator.userAgent.includes("Windows")) return;
    let active = true;
    let current: Update | null = null;
    let checking = false;
    async function refresh() {
      if (current || checking) return;
      checking = true;
      try {
        const available = await check({ timeout: 15000 });
        if (active) {
          current = available;
          setUpdate(available);
        } else {
          await available?.close();
        }
      } catch (error) {
        console.warn("Falha ao consultar atualizações do PrintNest", error);
      } finally {
        checking = false;
      }
    }
    void refresh();
    const timer = window.setInterval(refresh, 60 * 60 * 1000);
    return () => {
      active = false;
      window.clearInterval(timer);
      void current?.close();
    };
  }, []);

  if (!update) return null;
  async function install() {
    if (!update || installing) return;
    setInstalling(true);
    setFailed(false);
    try {
      await update.downloadAndInstall();
    } catch (error) {
      console.error("Falha ao instalar atualização", error);
      setFailed(true);
      setInstalling(false);
    }
  }

  return (
    <aside className="flex items-center justify-between gap-4 rounded-xl border border-[var(--accent)] bg-[var(--bg-card)] px-4 py-2 text-sm">
      <span role="status">
        {failed ? "Falha ao atualizar. Tente novamente." :
          `PrintNest ${update.version} disponível. Salve seu trabalho antes de instalar.`}
      </span>
      <button disabled={installing} onClick={install} className="font-semibold text-[var(--accent)]">
        {installing ? "Instalando…" : "Instalar atualização"}
      </button>
    </aside>
  );
}
