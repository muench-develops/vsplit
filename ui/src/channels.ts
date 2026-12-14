import type { ChannelMode } from "./api";

/** Modes "Kanäle" offers; the first is the default. */
export const CHANNEL_MODES: { label: string; mode: ChannelMode }[] = [
  { label: "Tauschen", mode: "swap" },
  { label: "Links auf beide", mode: "left_to_both" },
  { label: "Rechts auf beide", mode: "right_to_both" },
];

/** Result line of "Kanäle", naming the copy `stem_channels` wrote. */
export const channelsTitle = (written: string) => `Kanäle geschrieben: ${written.split(/[\\/]/).pop() ?? written}`;
