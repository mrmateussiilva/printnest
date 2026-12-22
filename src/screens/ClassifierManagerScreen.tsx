import React, { useEffect, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { openPath } from "@tauri-apps/plugin-opener";
import {
  Brain,
  Check,
  Edit3,
  FlaskConical,
  FolderOpen,
  KeyRound,
  Plus,
  RefreshCw,
  Save,
  Sparkles,
  Tag,
  Trash2,
} from "lucide-react";
import {
  addClassifierCategory,
  changeTrainingDir,
  ClassifierOverviewDto,
  clearClassifierCache,
  deleteClassifierCategory,
  diagnoseTestImage,
  evaluateCategories,
  type CategoryScore,
  forceRetrainClassifier,
  getClassifierOverview,
  renameClassifierCategory,
  saveKeywordRule,
  teachTestImage,
  TestLabDiagnosticDto,
} from "../lib/tauri";

interface Props {
  onStatusChange: (status: string) => void;
}

export const ClassifierManagerScreen: React.FC<Props> = ({ onStatusChange }) => {
  const [overview, setOverview] = useState<ClassifierOverviewDto | null>(null);
  const [subTab, setSubTab] = useState<"categories" | "rules" | "testlab">(
    "categories"
  );
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);

  // Regras editáveis
  const [ruleDrafts, setRuleDrafts] = useState<Record<string, string>>({});
  const [savedRuleCat, setSavedRuleCat] = useState<string | null>(null);

  // Test Lab
  const [diag, setDiag] = useState<TestLabDiagnosticDto | null>(null);
  const [teachCat, setTeachCat] = useState("");
  const [teachQual, setTeachQual] = useState("Boa");
  const [taughtOk, setTaughtOk] = useState(false);

  const showNotice = (msg: string) => {
    setNotice(msg);
    setTimeout(() => setNotice(null), 4000);
  };

  const refresh = async () => {
    try {
      const data = await getClassifierOverview();
      setOverview(data);
      const drafts: Record<string, string> = {};
      for (const cat of data.categories) {
        drafts[cat.name] = (data.rules[cat.name] ?? []).join(", ");
      }
      for (const [k, v] of Object.entries(data.rules)) {
        if (!(k in drafts)) {
          drafts[k] = v.join(", ");
        }
      }
      setRuleDrafts(drafts);
    } catch (e) {
      showNotice(`Erro ao carregar dados da IA: ${String(e)}`);
    }
  };

  useEffect(() => {
    refresh();
  }, []);

  const handleAddCategory = async () => {
    const name = window.prompt("Nome da nova categoria (ex: 3mm sp, lona):");
    if (!name || !name.trim()) return;
    await addClassifierCategory(name.trim());
    await refresh();
    showNotice(`Categoria "${name.trim()}" criada.`);
  };

  const handleRenameCategory = async (oldName: string) => {
    const newName = window.prompt(`Renomear "${oldName}" para:`, oldName);
    if (!newName || !newName.trim() || newName.trim() === oldName) return;
    await renameClassifierCategory(oldName, newName.trim());
    await refresh();
    showNotice(`Categoria renomeada para "${newName.trim()}".`);
  };

  const handleDeleteCategory = async (name: string) => {
    if (
      !window.confirm(
        `Excluir a categoria "${name}" e suas amostras da pasta de treinamento?`
      )
    ) {
      return;
    }
    await deleteClassifierCategory(name);
    await refresh();
    showNotice(`Categoria "${name}" excluída.`);
  };

  const handleSaveRule = async (cat: string) => {
    const raw = ruleDrafts[cat] ?? "";
    const kws = raw
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    await saveKeywordRule(cat, kws);
    setSavedRuleCat(cat);
    setTimeout(() => setSavedRuleCat(null), 2000);
    await refresh();
  };

  const handleChangeTrainingDir = async () => {
    const selected = await open({
      directory: true,
      multiple: false,
      title: "Selecione a pasta base de treinamentos",
    });
    if (typeof selected !== "string") return;
    setBusy(true);
    onStatusChange("Retreinando com nova pasta...");
    try {
      await changeTrainingDir(selected);
      await refresh();
      showNotice("Diretório de treinamento atualizado e modelo retreinado.");
    } finally {
      setBusy(false);
      onStatusChange("Pronto");
    }
  };

  const handleForceRetrain = async () => {
    setBusy(true);
    onStatusChange("Retreinando classificadores (Rust + Rayon)...");
    try {
      const msg = await forceRetrainClassifier();
      await refresh();
      showNotice(msg);
    } finally {
      setBusy(false);
      onStatusChange("Pronto");
    }
  };

  const handleClearCache = async () => {
    const msg = await clearClassifierCache();
    await refresh();
    showNotice(msg);
  };

  const handlePickTestImage = async () => {
    const selected = await open({
      multiple: false,
      title: "Selecione uma imagem para diagnosticar",
      filters: [
        { name: "Imagens", extensions: ["png", "jpg", "jpeg", "webp"] },
      ],
    });
    if (typeof selected !== "string") return;
    setBusy(true);
    onStatusChange("Diagnosticando imagem no Test Lab...");
    try {
      const res = await diagnoseTestImage(selected);
      setDiag(res);
      setTeachCat(res.category);
      const qNorm = res.quality.toLowerCase();
      setTeachQual(
        qNorm.includes("ruim")
          ? "Ruim"
          : qNorm.includes("aceit")
          ? "Aceitável"
          : "Boa"
      );
      setTaughtOk(false);
    } catch (e) {
      showNotice(`Erro no diagnóstico: ${String(e)}`);
    } finally {
      setBusy(false);
      onStatusChange("Pronto");
    }
  };

  const handleTeach = async () => {
    if (!diag || !teachCat.trim()) return;
    setBusy(true);
    try {
      await teachTestImage(teachCat.trim(), teachQual);
      setTaughtOk(true);
      await refresh();
      showNotice(
        `Imagem ensinada como [${teachCat.trim()}] / [${teachQual}]!`
      );
    } catch (error) {
      setTaughtOk(false);
      showNotice(String(error));
    } finally {
      setBusy(false);
    }
  };

  const [scores, setScores] = useState<CategoryScore[]>([]);
  const handleEvaluate = async () => {
    const folder = await open({ directory: true, title: "Pedidos de validação por categoria" });
    if (typeof folder !== "string") return;
    setBusy(true);
    setScores([]);
    try {
      setScores(await evaluateCategories(folder));
    } catch (error) {
      showNotice(String(error));
    } finally {
      setBusy(false);
    }
  };

  const confPct = diag?.categoryConfidence ?? 0;
  const confBarColor =
    confPct >= 80
      ? "bg-emerald-500"
      : confPct >= 50
      ? "bg-amber-500"
      : "bg-rose-500";

  return (
    <div className="flex flex-1 min-h-0 gap-4">
      {/* Sidebar KPIs + Ações Globais */}
      <aside className="w-[340px] shrink-0 flex flex-col gap-3 overflow-y-auto pr-1">
        <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)] flex flex-col gap-3">
          <div className="flex items-center gap-2">
            <Brain className="w-4 h-4 text-[var(--accent)]" />
            <h2 className="text-xs font-bold uppercase tracking-wider text-[var(--text-muted)]">
              KPIs do Modelo
            </h2>
          </div>

          <div className="grid grid-cols-2 gap-2.5">
            <div className="p-3 rounded-xl border border-[var(--border-color)] bg-[var(--bg-input)]">
              <p className="text-[11px] text-[var(--text-muted)]">Categorias</p>
              <p className="text-xl font-extrabold text-[var(--accent)]">
                {overview?.totalCategories ?? 0}
              </p>
            </div>
            <div className="p-3 rounded-xl border border-[var(--border-color)] bg-[var(--bg-input)]">
              <p className="text-[11px] text-[var(--text-muted)]">Amostras</p>
              <p className="text-xl font-extrabold text-[var(--text-primary)]">
                {overview?.totalSamples ?? 0}
              </p>
            </div>
          </div>

          <div className="p-3 rounded-xl border border-[var(--border-color)] bg-[var(--bg-input)] text-xs">
            <p className="text-[11px] text-[var(--text-muted)] mb-1">
              Cache Local JSON
            </p>
            {overview?.cacheExists ? (
              <p className="font-semibold text-emerald-500">
                Ativo ({overview.cacheSizeKb} KB)
              </p>
            ) : (
              <p className="font-semibold text-amber-500">
                Não gerado ainda
              </p>
            )}
          </div>
        </section>

        <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)] flex flex-col gap-2.5">
          <h2 className="text-xs font-bold uppercase tracking-wider text-[var(--text-muted)]">
            Diretório de Treinamento
          </h2>
          <p
            className="text-[11px] font-mono break-all p-2 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)] text-[var(--text-muted)]"
            title={overview?.trainingDir}
          >
            {overview?.trainingDir ?? "..."}
          </p>
          <div className="grid grid-cols-2 gap-2">
            <button
              onClick={handleChangeTrainingDir}
              disabled={busy}
              className="inline-flex items-center justify-center gap-1.5 px-2.5 py-2 text-xs font-medium rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)] hover:border-[var(--accent)] cursor-pointer disabled:opacity-40"
            >
              <FolderOpen className="w-3.5 h-3.5" />
              Alterar
            </button>
            <button
              onClick={() =>
                overview?.trainingDir && openPath(overview.trainingDir)
              }
              className="inline-flex items-center justify-center gap-1.5 px-2.5 py-2 text-xs font-medium rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)] hover:border-[var(--accent)] cursor-pointer"
            >
              Abrir Pasta
            </button>
          </div>
        </section>

        <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)] flex flex-col gap-2">
          <h2 className="text-xs font-bold uppercase tracking-wider text-[var(--text-muted)]">
            Manutenção do Modelo
          </h2>
          <button
            onClick={handleForceRetrain}
            disabled={busy}
            className="inline-flex items-center justify-center gap-2 py-2.5 px-3 text-xs font-bold rounded-xl bg-[var(--accent)] text-slate-950 hover:bg-[var(--accent-hover)] cursor-pointer disabled:opacity-40"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${busy ? "animate-spin" : ""}`} />
            Forçar Retreino Completo
          </button>
          <button
            onClick={handleClearCache}
            disabled={busy}
            className="inline-flex items-center justify-center gap-2 py-2 px-3 text-xs font-medium rounded-xl border border-rose-500/40 text-rose-500 hover:bg-rose-500/10 cursor-pointer disabled:opacity-40"
          >
            <Trash2 className="w-3.5 h-3.5" />
            Limpar Cache Local
          </button>
        </section>

        {notice && (
          <div className="p-3 rounded-xl border border-[var(--accent)]/40 bg-[var(--accent)]/10 text-xs text-[var(--text-primary)]">
            {notice}
          </div>
        )}
      </aside>

      {/* Painel Principal */}
      <main className="flex-1 flex flex-col min-w-0 gap-3">
        <div className="flex items-center gap-2">
          <button
            onClick={() => setSubTab("categories")}
            className={`inline-flex items-center gap-2 px-4 py-2 text-xs font-semibold rounded-xl border transition cursor-pointer ${
              subTab === "categories"
                ? "bg-[var(--accent)] text-slate-950 border-transparent"
                : "bg-[var(--bg-card)] text-[var(--text-muted)] border-[var(--border-color)] hover:text-[var(--text-primary)]"
            }`}
          >
            <Tag className="w-4 h-4" />
            Categorias ({overview?.totalCategories ?? 0})
          </button>
          <button
            onClick={() => setSubTab("rules")}
            className={`inline-flex items-center gap-2 px-4 py-2 text-xs font-semibold rounded-xl border transition cursor-pointer ${
              subTab === "rules"
                ? "bg-[var(--accent)] text-slate-950 border-transparent"
                : "bg-[var(--bg-card)] text-[var(--text-muted)] border-[var(--border-color)] hover:text-[var(--text-primary)]"
            }`}
          >
            <KeyRound className="w-4 h-4" />
            Regras de Palavras-Chave
          </button>
          <button
            onClick={() => setSubTab("testlab")}
            className={`inline-flex items-center gap-2 px-4 py-2 text-xs font-semibold rounded-xl border transition cursor-pointer ${
              subTab === "testlab"
                ? "bg-[var(--accent)] text-slate-950 border-transparent"
                : "bg-[var(--bg-card)] text-[var(--text-muted)] border-[var(--border-color)] hover:text-[var(--text-primary)]"
            }`}
          >
            <FlaskConical className="w-4 h-4" />
            Test Lab (Diagnóstico)
          </button>
        </div>

        {/* Sub-aba 1: Categorias */}
        {subTab === "categories" && (
          <div className="flex-1 flex flex-col min-h-0 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)] overflow-hidden">
            <div className="flex items-center justify-between px-4 py-3 border-b border-[var(--border-color)]">
              <span className="text-xs font-semibold text-[var(--text-muted)]">
                Gerenciar Categorias de Produção
              </span>
              <button
                onClick={handleAddCategory}
                className="inline-flex items-center gap-1.5 px-3 py-1.5 text-xs font-bold rounded-lg bg-[var(--accent)] text-slate-950 hover:bg-[var(--accent-hover)] cursor-pointer"
              >
                <Plus className="w-3.5 h-3.5" />
                Nova Categoria
              </button>
            </div>
            <div className="flex-1 overflow-y-auto divide-y divide-[var(--border-color)]">
              {(overview?.categories ?? []).map((cat) => (
                <div
                  key={cat.name}
                  className="flex items-center justify-between px-4 py-3 hover:bg-[var(--bg-input)]/60"
                >
                  <div>
                    <p className="text-sm font-semibold text-[var(--text-primary)]">
                      {cat.name}
                    </p>
                    <p className="text-[11px] text-[var(--text-muted)]">
                      {cat.sampleCount} amostra(s) no modelo
                    </p>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <button
                      onClick={() => openPath(cat.folderPath)}
                      className="px-2.5 py-1.5 text-xs rounded-lg border border-[var(--border-color)] hover:border-[var(--accent)] cursor-pointer"
                      title="Abrir pasta no Explorer"
                    >
                      <FolderOpen className="w-3.5 h-3.5" />
                    </button>
                    <button
                      onClick={() => handleRenameCategory(cat.name)}
                      className="px-2.5 py-1.5 text-xs rounded-lg border border-[var(--border-color)] hover:border-[var(--accent)] cursor-pointer"
                      title="Renomear"
                    >
                      <Edit3 className="w-3.5 h-3.5" />
                    </button>
                    <button
                      onClick={() => handleDeleteCategory(cat.name)}
                      className="px-2.5 py-1.5 text-xs rounded-lg border border-rose-500/30 text-rose-500 hover:bg-rose-500/10 cursor-pointer"
                      title="Excluir"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}

        {/* Sub-aba 2: Regras de Palavras-Chave */}
        {subTab === "rules" && (
          <div className="flex-1 flex flex-col min-h-0 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)] overflow-hidden">
            <div className="px-4 py-3 border-b border-[var(--border-color)] text-xs text-[var(--text-muted)]">
              Separe os sinônimos e termos por vírgula. Arquivos cujo nome contém esses termos recebem prioridade máxima (92%–99% de confiança).
            </div>
            <div className="flex-1 overflow-y-auto divide-y divide-[var(--border-color)]">
              {Object.keys(ruleDrafts)
                .sort()
                .map((cat) => (
                  <div
                    key={cat}
                    className="flex items-center gap-3 px-4 py-3"
                  >
                    <span className="w-36 shrink-0 text-xs font-bold text-[var(--text-primary)] truncate">
                      {cat}
                    </span>
                    <input
                      type="text"
                      value={ruleDrafts[cat] ?? ""}
                      onChange={(e) =>
                        setRuleDrafts((prev) => ({
                          ...prev,
                          [cat]: e.target.value,
                        }))
                      }
                      placeholder="ex: 3mm sp, sem pe, totem 3mm"
                      className="flex-1 text-xs px-3 py-2 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)] focus:outline-none focus:border-[var(--accent)]"
                    />
                    <button
                      onClick={() => handleSaveRule(cat)}
                      className="inline-flex items-center gap-1.5 px-3 py-2 text-xs font-semibold rounded-lg bg-slate-800 dark:bg-slate-200 text-white dark:text-slate-950 hover:opacity-90 cursor-pointer"
                    >
                      {savedRuleCat === cat ? (
                        <>
                          <Check className="w-3.5 h-3.5 text-emerald-400" />
                          Salvo
                        </>
                      ) : (
                        <>
                          <Save className="w-3.5 h-3.5" />
                          Salvar
                        </>
                      )}
                    </button>
                  </div>
                ))}
            </div>
          </div>
        )}

        {/* Sub-aba 3: Test Lab */}
        {subTab === "testlab" && (
          <div className="flex-1 flex flex-col min-h-0 gap-3 overflow-y-auto pr-1">
            <div className="flex items-center justify-between p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)]">
              <div>
                <h3 className="text-sm font-bold">
                  Laboratório de Diagnóstico Visual
                </h3>
                <p className="text-xs text-[var(--text-muted)]">
                  Selecione qualquer arte para inspecionar as features extraídas pelo Rust e ensinar o modelo em tempo real.
                </p>
              </div>
              <button
                onClick={handlePickTestImage}
                disabled={busy}
                className="inline-flex items-center gap-2 px-4 py-2.5 text-xs font-bold rounded-xl bg-[var(--accent)] text-slate-950 hover:bg-[var(--accent-hover)] cursor-pointer disabled:opacity-40"
              >
                <FlaskConical className="w-4 h-4" />
                Testar Imagem...
              </button>
            </div>

            <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)]">
              <h3 className="text-sm font-bold">Acertos por categoria de produção</h3>
              <p className="mt-1 text-xs text-[var(--text-muted)]">
                Use pedidos que ficaram fora do treino. Separe as imagens em subpastas com o nome da categoria correta.
              </p>
              <button disabled={busy} onClick={handleEvaluate} className="mt-3 text-sm underline disabled:opacity-50">
                Avaliar pasta de pedidos
              </button>
              {scores.length > 0 && <ul className="mt-3 space-y-1 text-sm">
                {scores.map(row => <li key={row.category}>
                  <strong>{row.category}</strong> · {row.correct} de {row.evaluated} corretas
                  {row.evaluated > 0 && ` (${Math.round(100 * row.correct / row.evaluated)}%)`}
                  {row.unreadable > 0 && ` · ${row.unreadable} ilegíveis`}
                </li>)}
              </ul>}
            </section>

            {diag && (
              <div className="grid grid-cols-1 lg:grid-cols-2 gap-3">
                {/* Preview */}
                <div className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)] flex flex-col gap-3">
                  <div className="flex items-center justify-between">
                    <span className="text-xs font-bold truncate">
                      {diag.filename}
                    </span>
                    <span className="text-xs text-[var(--text-muted)]">
                      {diag.widthCm} × {diag.heightCm} cm
                    </span>
                  </div>
                  <div className="h-72 rounded-xl checkerboard border border-[var(--border-color)] flex items-center justify-center p-3">
                    <img
                      src={diag.previewUrl}
                      alt={diag.filename}
                      className="max-h-full max-w-full object-contain"
                    />
                  </div>
                </div>

                {/* Diagnóstico & Ensino */}
                <div className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)] flex flex-col gap-4">
                  {/* Predição Principal */}
                  <div className="flex flex-col gap-2">
                    <div className="flex items-center justify-between">
                      <div>
                        <span className="text-[11px] uppercase text-[var(--text-muted)]">
                          Categoria Prevista
                        </span>
                        <p className="text-xl font-extrabold text-[var(--accent)]">
                          {diag.category}
                        </p>
                      </div>
                      <div className="text-right">
                        <span className="text-[11px] uppercase text-[var(--text-muted)]">
                          Qualidade
                        </span>
                        <p className="text-base font-bold">
                          ★ {diag.quality} ({diag.qualityConfidence.toFixed(0)}%)
                        </p>
                      </div>
                    </div>

                    <div className="w-full h-2.5 rounded-full bg-[var(--bg-input)] overflow-hidden">
                      <div
                        className={`h-full ${confBarColor} transition-all`}
                        style={{ width: `${Math.min(100, confPct)}%` }}
                      />
                    </div>
                    <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
                      <span>Confiança: {confPct.toFixed(1)}%</span>
                      {diag.ruleMatched && (
                        <span className="text-emerald-500 font-medium">
                          Regra casada: &ldquo;{diag.ruleMatched}&rdquo;
                        </span>
                      )}
                    </div>

                    {diag.alternatives.length > 0 && (
                      <div className="flex flex-wrap gap-1.5 pt-1">
                        {diag.alternatives.map(([c, p]) => (
                          <span
                            key={c}
                            className="px-2 py-0.5 text-[11px] rounded-md border border-[var(--border-color)] bg-[var(--bg-input)] text-[var(--text-muted)]"
                          >
                            {c}: {p.toFixed(1)}%
                          </span>
                        ))}
                      </div>
                    )}
                  </div>

                  {/* Grid de Métricas Extraídas */}
                  <div className="grid grid-cols-3 gap-2 text-xs">
                    <div className="p-2.5 rounded-lg bg-[var(--bg-input)] border border-[var(--border-color)]">
                      <p className="text-[10px] text-[var(--text-muted)]">Proporção</p>
                      <p className="font-bold">{diag.aspectRatio}</p>
                    </div>
                    <div className="p-2.5 rounded-lg bg-[var(--bg-input)] border border-[var(--border-color)]">
                      <p className="text-[10px] text-[var(--text-muted)]">Fill Ratio</p>
                      <p className="font-bold">{diag.fillRatioPct}%</p>
                    </div>
                    <div className="p-2.5 rounded-lg bg-[var(--bg-input)] border border-[var(--border-color)]">
                      <p className="text-[10px] text-[var(--text-muted)]">Complexidade</p>
                      <p className="font-bold">{diag.contourComplexity}</p>
                    </div>
                    <div className="p-2.5 rounded-lg bg-[var(--bg-input)] border border-[var(--border-color)]">
                      <p className="text-[10px] text-[var(--text-muted)]">Bordas Canny</p>
                      <p className="font-bold">{diag.edgeDensityPct}%</p>
                    </div>
                    <div className="p-2.5 rounded-lg bg-[var(--bg-input)] border border-[var(--border-color)]">
                      <p className="text-[10px] text-[var(--text-muted)]">Tenengrad</p>
                      <p className="font-bold">{diag.sharpnessTenengrad}</p>
                    </div>
                    <div className="p-2.5 rounded-lg bg-[var(--bg-input)] border border-[var(--border-color)]">
                      <p className="text-[10px] text-[var(--text-muted)]">Laplaciana</p>
                      <p className="font-bold">{diag.sharpnessLaplacianNorm}</p>
                    </div>
                  </div>

                  {/* Ensinar Modelo */}
                  <div className="pt-3 border-t border-[var(--border-color)] flex flex-col gap-2">
                    <span className="text-xs font-bold">
                      Ensinar esta imagem ao modelo
                    </span>
                    <div className="grid grid-cols-2 gap-2">
                      <select
                        value={teachCat}
                        onChange={(e) => setTeachCat(e.target.value)}
                        className="text-xs px-2.5 py-2 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)]"
                      >
                        {Array.from(
                          new Set([
                            ...(overview?.categories.map((c) => c.name) ?? []),
                            teachCat,
                          ])
                        )
                          .filter(Boolean)
                          .sort()
                          .map((cat) => (
                            <option key={cat} value={cat}>
                              {cat}
                            </option>
                          ))}
                      </select>
                      <select
                        value={teachQual}
                        onChange={(e) => setTeachQual(e.target.value)}
                        className="text-xs px-2.5 py-2 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)]"
                      >
                        <option value="Boa">★ Boa</option>
                        <option value="Aceitável">★ Aceitável</option>
                        <option value="Ruim">★ Ruim</option>
                      </select>
                    </div>
                    <button
                      onClick={handleTeach}
                      disabled={busy}
                      className="inline-flex items-center justify-center gap-2 py-2.5 px-4 text-xs font-bold rounded-xl bg-[var(--accent)] text-slate-950 hover:bg-[var(--accent-hover)] cursor-pointer disabled:opacity-40"
                    >
                      <Sparkles className="w-4 h-4" />
                      {taughtOk
                        ? "Aprendido com sucesso!"
                        : "Ensinar esta imagem ao modelo"}
                    </button>
                  </div>
                </div>
              </div>
            )}
          </div>
        )}
      </main>
    </div>
  );
};
