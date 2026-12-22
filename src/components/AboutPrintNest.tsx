import { useRef } from "react";
import { ArrowUpRight, X } from "lucide-react";

export function AboutPrintNest() {
  const dialog = useRef<HTMLDialogElement>(null);

  return (
    <>
      <button
        type="button"
        aria-haspopup="dialog"
        aria-label="Sobre o PrintNest, um software da Finderbit"
        onClick={() => dialog.current?.showModal()}
        className="inline-flex items-center gap-1 text-xs text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
      >
        Um software da <strong className="text-[var(--text-primary)]">Finderbit</strong>
        <span aria-hidden="true">·</span> Sobre <ArrowUpRight size={12} />
      </button>
      <dialog ref={dialog} aria-labelledby="about-heading" className="about-sheet m-auto w-[min(31rem,92vw)] max-h-[90vh] overflow-auto rounded-2xl border border-[var(--border-color)] bg-[var(--bg-card)] text-[var(--text-primary)] shadow-2xl backdrop:bg-black/65">
        <header className="flex items-center justify-between border-b border-[var(--border-color)] py-3 pl-6 pr-3">
          <h2 id="about-heading" className="text-sm font-semibold">Sobre o PrintNest</h2>
          <button type="button" aria-label="Fechar" onClick={() => dialog.current?.close()} className="rounded-lg p-2 hover:bg-[var(--bg-input)] cursor-pointer">
            <X size={18} />
          </button>
        </header>
        <div className="p-6 sm:p-8">
          <div className="about-proof relative flex min-h-40 items-center justify-center bg-[var(--bg-input)]">
            <strong className="text-5xl font-black tracking-tighter">PrintNest<span className="text-[var(--accent)]">.</span></strong>
            <div aria-hidden="true" className="absolute right-4 bottom-4 flex gap-1">
              {["#0097ad", "#d94c83", "#edc64b", "#394150"].map(ink =>
                <span key={ink} className="size-2.5" style={{ backgroundColor: ink }} />
              )}
            </div>
          </div>
          <p className="mt-6 text-sm leading-relaxed text-[var(--text-muted)]">
            Da classificação das artes ao encaixe no rolo, o PrintNest ajuda a preparar cada montagem para impressão.
          </p>
          <p className="mt-6 border-t border-[var(--border-color)] pt-5 text-sm">
            Software criado e desenvolvido pela <strong>Finderbit</strong>.
          </p>
        </div>
      </dialog>
    </>
  );
}
