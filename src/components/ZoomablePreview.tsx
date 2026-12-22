import React, { useState } from "react";
import { openPath } from "@tauri-apps/plugin-opener";
import {
  FolderOpen,
  Maximize2,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { RollPackSummary } from "../lib/tauri";

interface Props {
  summary: RollPackSummary | null;
}

export const ZoomablePreview: React.FC<Props> = ({ summary }) => {
  const [zoom, setZoom] = useState(1);
  const [offset, setOffset] = useState({ x: 0, y: 0 });
  const [dragging, setDragging] = useState(false);
  const [dragStart, setDragStart] = useState({ x: 0, y: 0 });

  if (!summary) {
    return (
      <div className="flex flex-col items-center justify-center h-full rounded-xl border border-dashed border-[var(--border-color)] bg-[var(--bg-input)] text-[var(--text-muted)] gap-2">
        <p className="text-sm font-medium">Nenhum rolo gerado ainda</p>
        <p className="text-xs">
          Carregue uma pasta e clique em &ldquo;Montar Rolo&rdquo; para visualizar o resultado aqui.
        </p>
      </div>
    );
  }

  const isWindows = navigator.userAgent.toLowerCase().includes("windows");
  const previewUrl = `${
    isWindows ? "http://preview.localhost" : "preview://localhost"
  }/roll-result?v=${summary.previewVersion}`;

  const handleWheel = (e: React.WheelEvent) => {
    e.preventDefault();
    const factor = e.deltaY < 0 ? 1.15 : 0.87;
    setZoom((z) => Math.min(8, Math.max(0.2, +(z * factor).toFixed(2))));
  };

  const handleMouseDown = (e: React.MouseEvent) => {
    setDragging(true);
    setDragStart({ x: e.clientX - offset.x, y: e.clientY - offset.y });
  };

  const handleMouseMove = (e: React.MouseEvent) => {
    if (!dragging) return;
    setOffset({ x: e.clientX - dragStart.x, y: e.clientY - dragStart.y });
  };

  const resetView = () => {
    setZoom(1);
    setOffset({ x: 0, y: 0 });
  };

  return (
    <div className="flex flex-col h-full gap-3">
      {/* KPI Bar */}
      <div className="grid grid-cols-5 gap-2.5">
        <div className="p-3 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)]">
          <p className="text-[11px] text-[var(--text-muted)]">Aproveitamento</p>
          <p className="text-lg font-bold text-emerald-500">
            {summary.yieldPct.toFixed(1)}%
          </p>
        </div>
        <div className="p-3 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)]">
          <p className="text-[11px] text-[var(--text-muted)]">Desperdício</p>
          <p className="text-lg font-bold text-amber-500">
            {summary.wastePct.toFixed(1)}%
          </p>
        </div>
        <div className="p-3 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)]">
          <p className="text-[11px] text-[var(--text-muted)]">Dimensão Final</p>
          <p className="text-sm font-bold text-[var(--text-primary)] mt-1">
            {summary.finalWidthCm} × {summary.finalHeightCm} cm
          </p>
        </div>
        <div className="p-3 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)]">
          <p className="text-[11px] text-[var(--text-muted)]">Área Total</p>
          <p className="text-sm font-bold text-[var(--text-primary)] mt-1">
            {summary.totalAreaM2} m² ({summary.packedCount} de {summary.requestedCount} artes conferidas)
          </p>
        </div>
        <div className="p-3 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)]">
          <p className="text-[11px] text-[var(--text-muted)]">Tempo Rust</p>
          <p className="text-lg font-bold text-[var(--accent)]">
            {summary.elapsedSeconds.toFixed(2)}s
          </p>
        </div>
      </div>

      {/* Toolbar */}
      <div className="flex items-center justify-between px-3 py-2 rounded-xl border border-[var(--border-color)] bg-[var(--bg-card)]">
        <div className="flex items-center gap-1.5">
          <button
            onClick={() => setZoom((z) => Math.min(8, +(z * 1.25).toFixed(2)))}
            className="p-1.5 rounded-lg border border-[var(--border-color)] hover:border-[var(--accent)] cursor-pointer"
            title="Aumentar Zoom"
          >
            <ZoomIn className="w-4 h-4" />
          </button>
          <button
            onClick={() => setZoom((z) => Math.max(0.2, +(z * 0.8).toFixed(2)))}
            className="p-1.5 rounded-lg border border-[var(--border-color)] hover:border-[var(--accent)] cursor-pointer"
            title="Diminuir Zoom"
          >
            <ZoomOut className="w-4 h-4" />
          </button>
          <button
            onClick={resetView}
            className="inline-flex items-center gap-1 px-2.5 py-1.5 text-xs rounded-lg border border-[var(--border-color)] hover:border-[var(--accent)] cursor-pointer"
          >
            <Maximize2 className="w-3.5 h-3.5" />
            {Math.round(zoom * 100)}%
          </button>
        </div>

        <div className="flex items-center gap-2">
          <button
            onClick={() => openPath(summary.outputPath)}
            className="inline-flex items-center gap-1.5 px-3 py-1.5 text-xs font-semibold rounded-lg bg-[var(--accent)] text-slate-950 hover:bg-[var(--accent-hover)] cursor-pointer"
          >
            <FolderOpen className="w-3.5 h-3.5" />
            Abrir Imagem Final
          </button>
        </div>
      </div>

      {/* Viewport */}
      <div
        onWheel={handleWheel}
        onMouseDown={handleMouseDown}
        onMouseMove={handleMouseMove}
        onMouseUp={() => setDragging(false)}
        onMouseLeave={() => setDragging(false)}
        className="flex-1 rounded-xl border border-[var(--border-color)] checkerboard overflow-hidden relative flex items-center justify-center cursor-grab active:cursor-grabbing select-none"
      >
        <img
          src={previewUrl}
          alt="Preview do rolo"
          draggable={false}
          style={{
            transform: `translate(${offset.x}px, ${offset.y}px) scale(${zoom})`,
            transformOrigin: "center center",
          }}
          className="max-h-full max-w-full object-contain shadow-xl transition-transform duration-75"
        />
      </div>
    </div>
  );
};
