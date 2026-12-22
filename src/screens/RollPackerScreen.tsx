import React, { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  FolderOpen,
  Image as ImageIcon,
  Layers,
  Play,
  RefreshCw,
  Square,
  Terminal,
  Trash2,
} from "lucide-react";
import {
  cancelCurrentTask,
  clearFolderCache,
  ImageItemDto,
  listCategories,
  loadImagesFromFolder,
  LogEntry,
  RollPackRequest,
  RollPackSummary,
  runRollPacker,
  updateItemCategory,
  updateItemQuality,
} from "../lib/tauri";
import { ImageCard } from "../components/ImageCard";
import { LogConsole } from "../components/LogConsole";
import { ZoomablePreview } from "../components/ZoomablePreview";

interface Props {
  onStatusChange: (status: string) => void;
}

export const RollPackerScreen: React.FC<Props> = ({ onStatusChange }) => {
  const [folder, setFolder] = useState("");
  const [larguraCm, setLarguraCm] = useState(125);
  const [margemCm, setMargemCm] = useState(0.5);
  const [espacoCm, setEspacoCm] = useState(0.3);
  const [threshold, setThreshold] = useState(245);
  const [stepPx, setStepPx] = useState(8);
  const [allowRotate, setAllowRotate] = useState(true);
  const [performanceMode, setPerformanceMode] = useState<
    "fast" | "balanced" | "quality"
  >("balanced");
  const [outputName, setOutputName] = useState("rolo_final.jpg");
  const [labelPosition, setLabelPosition] = useState("external_bottom_right");
  const [labelDate, setLabelDate] = useState("");
  const [labelColorHex, setLabelColorHex] = useState("#000000");

  const [items, setItems] = useState<ImageItemDto[]>([]);
  const [categories, setCategories] = useState<string[]>([
    "3mm sp",
    "6mm cp",
    "poliondas",
    "adesivo",
    "lona",
  ]);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [summary, setSummary] = useState<RollPackSummary | null>(null);
  const [busy, setBusy] = useState(false);
  const [activeTab, setActiveTab] = useState<"cards" | "preview" | "logs">(
    "cards"
  );

  useEffect(() => {
    listCategories()
      .then((cats) => {
        if (cats.length > 0) setCategories(cats);
      })
      .catch(() => {});

    const unlistenLog = listen<LogEntry>("roll-log", (ev) => {
      setLogs((prev) => [...prev, ev.payload]);
    });
    const unlistenStatus = listen<string>("roll-status", (ev) => {
      onStatusChange(ev.payload);
    });

    return () => {
      unlistenLog.then((f) => f());
      unlistenStatus.then((f) => f());
    };
  }, [onStatusChange]);

  const appendLog = (text: string, level: LogEntry["level"] = "info") => {
    setLogs((prev) => [...prev, { text, level }]);
  };

  const handleChooseFolder = async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Selecione a pasta com as artes",
    });
    if (typeof selected === "string") {
      setFolder(selected);
    }
  };

  const handleLoadImages = async () => {
    if (!folder) {
      appendLog("⚠ Selecione uma pasta antes de carregar.\n", "warn");
      setActiveTab("logs");
      return;
    }
    setBusy(true);
    try {
      const loaded = await loadImagesFromFolder({
        folder,
        larguraCm,
        margemCm,
        threshold,
      });
      setItems(loaded);
      const cats = await listCategories();
      if (cats.length > 0) setCategories(cats);
      setActiveTab("cards");
    } catch (err) {
      appendLog(`✗ Erro ao carregar imagens: ${String(err)}\n`, "err");
      setActiveTab("logs");
    } finally {
      setBusy(false);
    }
  };

  const handleClearCache = async () => {
    if (!folder) return;
    try {
      const msg = await clearFolderCache(folder);
      appendLog(`🧹 ${msg}\n`, "info");
    } catch (err) {
      appendLog(`✗ Erro ao limpar cache: ${String(err)}\n`, "err");
    }
  };

  const handleRunPack = async () => {
    if (!folder || items.length === 0) {
      appendLog("⚠ Carregue as imagens primeiro antes de montar o rolo.\n", "warn");
      setActiveTab("logs");
      return;
    }
    setBusy(true);
    setActiveTab("logs");
    try {
      const r = parseInt(labelColorHex.slice(1, 3), 16) || 0;
      const g = parseInt(labelColorHex.slice(3, 5), 16) || 0;
      const b = parseInt(labelColorHex.slice(5, 7), 16) || 0;
      const req: RollPackRequest = {
        folder,
        larguraCm,
        margemCm,
        espacoCm,
        threshold,
        stepPx,
        allowRotate,
        outputName,
        performanceMode,
        labelPosition,
        labelDate,
        labelTextColor: [r, g, b, 255],
      };
      const res = await runRollPacker(req);
      setSummary(res);
      setActiveTab("preview");
    } catch (err) {
      appendLog(`✗ ${String(err)}\n`, "err");
      onStatusChange("Erro / Cancelado");
    } finally {
      setBusy(false);
    }
  };

  const handleCategoryChange = async (itemId: number, category: string) => {
    try {
      await updateItemCategory(itemId, category, true);
    } catch (error) {
      appendLog(`Falha ao salvar a correção: ${String(error)}\n`, "err");
      setActiveTab("logs");
      return;
    }
    setItems((prev) =>
      prev.map((it) =>
        it.id === itemId
          ? { ...it, category, categoryConfidence: 100 }
          : it
      )
    );
  };

  const handleAddCategory = async (itemId: number) => {
    const newCat = window.prompt("Nome da nova categoria:");
    if (!newCat || !newCat.trim()) return;
    const clean = newCat.trim();
    if (!categories.includes(clean)) {
      setCategories((prev) => [...prev, clean].sort());
    }
    await handleCategoryChange(itemId, clean);
  };

  const handleQualityChange = async (itemId: number, quality: string) => {
    try {
      await updateItemQuality(itemId, quality, true);
    } catch (error) {
      appendLog(`Falha ao salvar a correção: ${String(error)}\n`, "err");
      setActiveTab("logs");
      return;
    }
    setItems((prev) =>
      prev.map((it) =>
        it.id === itemId ? { ...it, quality, qualityConfidence: 100 } : it
      )
    );
  };

  return (
    <div className="flex flex-1 min-h-0 gap-4">
      {/* Sidebar de Parâmetros */}
      <aside className="w-[370px] shrink-0 flex flex-col gap-3 overflow-y-auto pr-1">
        {/* Pasta de Origem */}
        <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)] flex flex-col gap-2.5">
          <h2 className="text-xs font-bold uppercase tracking-wider text-[var(--text-muted)]">
            1. Pasta das Artes
          </h2>
          <div className="flex gap-2">
            <input
              type="text"
              value={folder}
              onChange={(e) => setFolder(e.target.value)}
              placeholder="Selecione a pasta..."
              className="flex-1 text-xs px-3 py-2 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)] focus:outline-none focus:border-[var(--accent)]"
            />
            <button
              onClick={handleChooseFolder}
              disabled={busy}
              className="px-3 py-2 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)] hover:border-[var(--accent)] cursor-pointer disabled:opacity-50"
              title="Escolher Pasta"
            >
              <FolderOpen className="w-4 h-4" />
            </button>
          </div>
          <div className="flex gap-2">
            <button
              onClick={handleLoadImages}
              disabled={busy || !folder}
              className="flex-1 inline-flex items-center justify-center gap-1.5 px-3 py-2 text-xs font-semibold rounded-lg bg-slate-800 dark:bg-slate-200 text-white dark:text-slate-950 hover:opacity-90 cursor-pointer disabled:opacity-40"
            >
              <RefreshCw className={`w-3.5 h-3.5 ${busy ? "animate-spin" : ""}`} />
              Carregar Artes
            </button>
            <button
              onClick={handleClearCache}
              disabled={busy || !folder}
              className="px-2.5 py-2 text-xs rounded-lg border border-[var(--border-color)] text-[var(--text-muted)] hover:text-rose-500 hover:border-rose-500/40 cursor-pointer disabled:opacity-40"
              title="Limpar .ajudante_cache da pasta"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          </div>
        </section>

        {/* Medidas do Rolo */}
        <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)] flex flex-col gap-3">
          <h2 className="text-xs font-bold uppercase tracking-wider text-[var(--text-muted)]">
            2. Configuração do Rolo
          </h2>
          <div className="grid grid-cols-3 gap-2">
            <label className="flex flex-col gap-1">
              <span className="text-[11px] text-[var(--text-muted)]">Largura (cm)</span>
              <input
                type="number"
                step="0.5"
                value={larguraCm}
                onChange={(e) => setLarguraCm(Number(e.target.value))}
                className="text-xs px-2.5 py-1.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)]"
              />
            </label>
            <label className="flex flex-col gap-1">
              <span className="text-[11px] text-[var(--text-muted)]">Margem (cm)</span>
              <input
                type="number"
                step="0.1"
                value={margemCm}
                onChange={(e) => setMargemCm(Number(e.target.value))}
                className="text-xs px-2.5 py-1.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)]"
              />
            </label>
            <label className="flex flex-col gap-1">
              <span className="text-[11px] text-[var(--text-muted)]">Espaço (cm)</span>
              <input
                type="number"
                step="0.1"
                value={espacoCm}
                onChange={(e) => setEspacoCm(Number(e.target.value))}
                className="text-xs px-2.5 py-1.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)]"
              />
            </label>
          </div>

          <div className="grid grid-cols-2 gap-2">
            <label className="flex flex-col gap-1">
              <span className="text-[11px] text-[var(--text-muted)]">Threshold Branco</span>
              <input
                type="number"
                min={180}
                max={255}
                value={threshold}
                onChange={(e) => setThreshold(Number(e.target.value))}
                className="text-xs px-2.5 py-1.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)]"
              />
            </label>
            <label className="flex flex-col gap-1">
              <span className="text-[11px] text-[var(--text-muted)]">Step Encaixe (px)</span>
              <input
                type="number"
                min={2}
                max={32}
                value={stepPx}
                onChange={(e) => setStepPx(Number(e.target.value))}
                className="text-xs px-2.5 py-1.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)]"
              />
            </label>
          </div>

          <div className="flex items-center justify-between pt-1">
            <span className="text-xs text-[var(--text-primary)]">Perfil de Performance</span>
            <div className="inline-flex rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)] p-0.5 text-[11px]">
              {(["fast", "balanced", "quality"] as const).map((mode) => (
                <button
                  key={mode}
                  onClick={() => setPerformanceMode(mode)}
                  className={`px-2.5 py-1 rounded-md font-medium cursor-pointer transition ${
                    performanceMode === mode
                      ? "bg-[var(--accent)] text-slate-950"
                      : "text-[var(--text-muted)]"
                  }`}
                >
                  {mode === "fast" ? "Rápido" : mode === "balanced" ? "Equil." : "Máximo"}
                </button>
              ))}
            </div>
          </div>

          <label className="inline-flex items-center gap-2 text-xs cursor-pointer">
            <input
              type="checkbox"
              checked={allowRotate}
              onChange={(e) => setAllowRotate(e.target.checked)}
              className="accent-[var(--accent)]"
            />
            Permitir rotação automática (90° / 270° / ângulos)
          </label>
        </section>

        {/* Rótulos & Saída */}
        <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)] flex flex-col gap-3">
          <h2 className="text-xs font-bold uppercase tracking-wider text-[var(--text-muted)]">
            3. Rótulo & Saída
          </h2>

          <div className="grid grid-cols-2 gap-2">
            <label className="flex flex-col gap-1">
              <span className="text-[11px] text-[var(--text-muted)]">Posição Rótulo</span>
              <select
                value={labelPosition}
                onChange={(e) => setLabelPosition(e.target.value)}
                className="text-xs px-2 py-1.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)]"
              >
                <option value="external_bottom_right">Ext. Inferior Dir.</option>
                <option value="external_bottom_center">Ext. Inferior Centro</option>
                <option value="external_bottom_left">Ext. Inferior Esq.</option>
                <option value="overlay_bottom_right">Overlay Inf. Dir.</option>
                <option value="overlay_bottom_left">Overlay Inf. Esq.</option>
                <option value="overlay_top_right">Overlay Sup. Dir.</option>
                <option value="overlay_top_left">Overlay Sup. Esq.</option>
              </select>
            </label>
            <label className="flex flex-col gap-1">
              <span className="text-[11px] text-[var(--text-muted)]">Data de Envio</span>
              <input
                type="text"
                placeholder="ex: 10/12"
                value={labelDate}
                onChange={(e) => setLabelDate(e.target.value)}
                className="text-xs px-2.5 py-1.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)]"
              />
            </label>
          </div>

          <div className="grid grid-cols-3 gap-2 items-end">
            <label className="col-span-2 flex flex-col gap-1">
              <span className="text-[11px] text-[var(--text-muted)]">Arquivo de Saída</span>
              <input
                type="text"
                value={outputName}
                onChange={(e) => setOutputName(e.target.value)}
                className="text-xs px-2.5 py-1.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)]"
              />
            </label>
            <label className="flex flex-col gap-1">
              <span className="text-[11px] text-[var(--text-muted)]">Cor Texto</span>
              <div className="flex items-center gap-1.5 px-2 py-1 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)]">
                <input
                  type="color"
                  value={labelColorHex}
                  onChange={(e) => setLabelColorHex(e.target.value)}
                  className="w-5 h-5 rounded cursor-pointer bg-transparent border-0"
                />
                <span className="text-[11px] font-mono text-[var(--text-muted)]">
                  {labelColorHex}
                </span>
              </div>
            </label>
          </div>
        </section>

        {/* Botão Principal */}
        <div className="flex gap-2 mt-auto">
          <button
            onClick={handleRunPack}
            disabled={busy || items.length === 0}
            className="flex-1 inline-flex items-center justify-center gap-2 py-3 px-4 rounded-xl text-sm font-bold bg-[var(--accent)] text-slate-950 hover:bg-[var(--accent-hover)] shadow-md shadow-[var(--accent)]/20 cursor-pointer disabled:opacity-40 transition"
          >
            <Play className="w-4 h-4 fill-current" />
            {busy ? "Processando..." : `Montar Rolo (${items.length})`}
          </button>
          {busy && (
            <button
              onClick={() => cancelCurrentTask()}
              className="px-3.5 py-3 rounded-xl bg-rose-500 text-white hover:bg-rose-600 cursor-pointer"
              title="Cancelar operação"
            >
              <Square className="w-4 h-4 fill-current" />
            </button>
          )}
        </div>
      </aside>

      {/* Painel Principal com Abas */}
      <main className="flex-1 flex flex-col min-w-0 gap-3">
        <div className="flex items-center gap-2">
          <button
            onClick={() => setActiveTab("cards")}
            className={`inline-flex items-center gap-2 px-4 py-2 text-xs font-semibold rounded-xl border transition cursor-pointer ${
              activeTab === "cards"
                ? "bg-[var(--accent)] text-slate-950 border-transparent"
                : "bg-[var(--bg-card)] text-[var(--text-muted)] border-[var(--border-color)] hover:text-[var(--text-primary)]"
            }`}
          >
            <Layers className="w-4 h-4" />
            Artes Carregadas ({items.length})
          </button>
          <button
            onClick={() => setActiveTab("preview")}
            className={`inline-flex items-center gap-2 px-4 py-2 text-xs font-semibold rounded-xl border transition cursor-pointer ${
              activeTab === "preview"
                ? "bg-[var(--accent)] text-slate-950 border-transparent"
                : "bg-[var(--bg-card)] text-[var(--text-muted)] border-[var(--border-color)] hover:text-[var(--text-primary)]"
            }`}
          >
            <ImageIcon className="w-4 h-4" />
            Preview do Rolo
          </button>
          <button
            onClick={() => setActiveTab("logs")}
            className={`inline-flex items-center gap-2 px-4 py-2 text-xs font-semibold rounded-xl border transition cursor-pointer ${
              activeTab === "logs"
                ? "bg-[var(--accent)] text-slate-950 border-transparent"
                : "bg-[var(--bg-card)] text-[var(--text-muted)] border-[var(--border-color)] hover:text-[var(--text-primary)]"
            }`}
          >
            <Terminal className="w-4 h-4" />
            Console ({logs.length})
          </button>
        </div>

        <div className="flex-1 min-h-0">
          {activeTab === "cards" && (
            <div className="h-full overflow-y-auto pr-1">
              {items.length === 0 ? (
                <div className="h-full flex flex-col items-center justify-center rounded-xl border border-dashed border-[var(--border-color)] bg-[var(--bg-input)] text-[var(--text-muted)] gap-2">
                  <Layers className="w-10 h-10 opacity-30" />
                  <p className="text-sm font-medium">Nenhuma arte carregada</p>
                  <p className="text-xs">
                    Selecione a pasta na barra lateral e clique em &ldquo;Carregar Artes&rdquo;.
                  </p>
                </div>
              ) : (
                <div className="grid grid-cols-2 xl:grid-cols-3 2xl:grid-cols-4 gap-3 pb-4">
                  {items.map((item) => (
                    <ImageCard
                      key={item.id}
                      item={item}
                      categories={categories}
                      onCategoryChange={handleCategoryChange}
                      onQualityChange={handleQualityChange}
                      onAddCategory={handleAddCategory}
                    />
                  ))}
                </div>
              )}
            </div>
          )}

          {activeTab === "preview" && <ZoomablePreview summary={summary} />}

          {activeTab === "logs" && (
            <LogConsole logs={logs} onClear={() => setLogs([])} />
          )}
        </div>
      </main>
    </div>
  );
};
