import type { MidSide } from "./api";

/** Result line of "Mitte/Seite (ohne Modell)"; core notes stay in English like elsewhere. */
export const midSideTitle = ({ notes }: Pick<MidSide, "notes">) =>
  ["Mitte und Seite geschrieben", ...notes].join(" · ");
