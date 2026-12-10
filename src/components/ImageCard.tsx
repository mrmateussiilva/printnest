import React, { useState } from "react";
import { CheckCircle2, Sparkles } from "lucide-react";
import { ImageItemDto } from "../lib/tauri";

interface Props {
  item: ImageItemDto;
  categories: string[];
  onCategoryChange: (itemId: number, category: string) => Promise<void>;
  onQualityChange: (itemId: number, quality: string) => Promise<void>;
  onAddCategory: (itemId: number) => Promise<void>;
}

const QUALITIES = ["Boa", "Aceitável", "Ruim"];

export const ImageCard: React.FC<Props> = ({
  item,
  categories,
  onCategoryChange,
  onQualityChange,
  onAddCategory,
}) => {
  const [learned, setLearned] = useState(false);

  const conf = item.categoryConfidence;
  const badgeColor =
    conf >= 80
      ? "bg-emerald-500/15 text-emerald-600 dark:text-emerald-400 border-emerald-500/30"
      : conf >= 50
      ? "bg-amber-500/15 text-amber-600 dark:text-amber-400 border-amber-500/30"
      : "bg-rose-500/15 text-rose-600 dark:text-rose-400 border-rose-500/30";

  const qualLower = item.quality.toLowerCase();
  const qualBorder = qualLower.includes("boa")
    ? "border-emerald-500/50 text-emerald-600 dark:text-emerald-400"
    : qualLower.includes("ruim")
    ? "border-rose-500/50 text-rose-600 dark:text-rose-400"
    : "border-amber-500/50 text-amber-600 dark:text-amber-400";

  const allCats = Array.from(new Set([...categories, item.category])).sort();

  const handleCatSelect = async (val: string) => {
    if (val === "__NEW__") {
      await onAddCategory(item.id);
      setLearned(true);
      setTimeout(() => setLearned(false), 2500);
      return;
    }
    await onCategoryChange(item.id, val);
    setLearned(true);
    setTimeout(() => setLearned(false), 2500);
  };

  const handleQualSelect = async (val: string) => {
    await onQualityChange(item.id, val);
    setLearned(true);
    setTimeout(() => setLearned(false), 2500);
  };

  return (
    <div className="flex flex-col rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)] overflow-hidden shadow-xs hover:border-[var(--accent)]/60 transition">
      <div className="relative h-40 checkerboard flex items-center justify-center p-2">
        <img
          src={item.thumbUrl}
          alt={item.name}
          className="max-h-full max-w-full object-contain drop-shadow-xs"
          loading="lazy"
        />
        <span
          title={
            item.categoryAlternatives.length > 0
              ? "Alternativas: " +
                item.categoryAlternatives
                  .map(([c, p]) => `${c} (${p.toFixed(0)}%)`)
                  .join(", ")
              : "Confiança da classificação"
          }
          className={`absolute top-2 right-2 px-2 py-0.5 text-[11px] font-semibold rounded-full border ${badgeColor}`}
        >
          {conf.toFixed(0)}%
        </span>
        {learned && (
          <span className="absolute top-2 left-2 inline-flex items-center gap-1 px-2 py-0.5 text-[11px] font-semibold rounded-full bg-[var(--accent)] text-slate-950 shadow">
            <Sparkles className="w-3 h-3" />
            Aprendido!
          </span>
        )}
      </div>

      <div className="p-3 flex flex-col gap-2">
        <div className="flex items-center justify-between gap-2">
          <p
            className="text-xs font-semibold truncate text-[var(--text-primary)]"
            title={item.name}
          >
            {item.name}
          </p>
          <span className="text-[11px] text-[var(--text-muted)] shrink-0">
            {item.widthCm}×{item.heightCm}cm
          </span>
        </div>

        <div className="grid grid-cols-2 gap-2">
          <select
            value={item.category}
            onChange={(e) => handleCatSelect(e.target.value)}
            className="w-full text-xs px-2 py-1.5 rounded-lg border border-[var(--border-color)] bg-[var(--bg-input)] text-[var(--text-primary)] focus:outline-none focus:border-[var(--accent)]"
          >
            {allCats.map((cat) => (
              <option key={cat} value={cat}>
                {cat}
              </option>
            ))}
            <option value="__NEW__">+ Nova categoria...</option>
          </select>

          <select
            value={
              QUALITIES.find((q) => q.toLowerCase() === qualLower) ?? "Boa"
            }
            onChange={(e) => handleQualSelect(e.target.value)}
            className={`w-full text-xs font-medium px-2 py-1.5 rounded-lg border bg-[var(--bg-input)] focus:outline-none ${qualBorder}`}
          >
            {QUALITIES.map((q) => (
              <option key={q} value={q}>
                ★ {q}
              </option>
            ))}
          </select>
        </div>

        {conf >= 99.9 && (
          <div className="flex items-center gap-1 text-[10px] text-emerald-500">
            <CheckCircle2 className="w-3 h-3" />
            Confirmado / Regra exata
          </div>
        )}
      </div>
    </div>
  );
};
