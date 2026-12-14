import { Plus, X } from "@phosphor-icons/react";
import { useState } from "react";
import { addMember, candidates, removeMember, type Member } from "./ensemble";
import type { Model } from "./selection";

/**
 * "Mehrere Modelle mitteln": further installed models with a weight against the chosen
 * model (1,0). `members` is `null` while the switch is off.
 */
export function ModelEnsemble({ models, chosen, members, onChange }: { models: Model[]; chosen: string | null; members: Member[] | null; onChange: (members: Member[] | null) => void }) {
  const added = (members ?? []).filter((m) => m.model !== chosen);
  const offer = candidates(models, chosen, added);
  const [pick, setPick] = useState("");
  const next = offer.some((m) => m.id === pick) ? pick : (offer[0]?.id ?? "");
  const name = (id: string) => models.find((m) => m.id === id)?.name ?? id;
  const setWeight = (model: string, weight: string) => onChange(added.map((m) => (m.model === model ? { ...m, weight } : m)));

  return (
    <div className="mt-3 flex flex-col gap-2">
      <label className="flex cursor-pointer items-center gap-2 text-sm">
        <input type="checkbox" className="accent-[var(--accent)]" checked={members !== null} onChange={(e) => onChange(e.target.checked ? [] : null)} />
        Mehrere Modelle mitteln
      </label>
      {members !== null && (
        <div className="flex flex-col gap-2 pl-6 text-sm">
          <p className="text-muted">Gewichte zählen relativ zum gewählten Modell (1,0). Stems, die nicht jedes Modell liefert, meldet der Start als Fehler.</p>
          {added.map((m) => (
            <div key={m.model} className="flex flex-wrap items-end gap-3">
              <label className="flex flex-col gap-1">
                Gewicht {name(m.model)}
                <input type="number" min="0" step="0.1" className="btn w-24 tabular-nums" value={m.weight} onChange={(e) => setWeight(m.model, e.target.value)} />
              </label>
              <button type="button" className="btn" onClick={() => onChange(removeMember(added, m.model))}>
                <X size={18} aria-hidden="true" />
                {name(m.model)} entfernen
              </button>
            </div>
          ))}
          {offer.length > 0 ? (
            <div className="flex flex-wrap items-end gap-3">
              <label className="flex flex-col gap-1">
                Weiteres Modell
                <select className="btn cursor-pointer" value={next} onChange={(e) => setPick(e.target.value)}>
                  {offer.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.name}
                    </option>
                  ))}
                </select>
              </label>
              <button type="button" className="btn" onClick={() => onChange(addMember(added, next))}>
                <Plus size={18} aria-hidden="true" />
                Hinzufügen
              </button>
            </div>
          ) : (
            <p className="text-muted">{added.length ? "Alle installierten Modelle sind dabei." : "Kein weiteres Modell installiert; erst eines herunterladen."}</p>
          )}
        </div>
      )}
    </div>
  );
}
