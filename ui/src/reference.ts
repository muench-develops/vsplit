import { decibel } from "./mixing";

/** "SDR 7,4 dB · SI-SDR 6,9 dB" for one stem against its reference. */
export const referenceTitle = ({ sdr_db, si_sdr_db }: { sdr_db: number; si_sdr_db: number }) =>
  `SDR ${decibel(sdr_db, false, "dB")} · SI-SDR ${decibel(si_sdr_db, false, "dB")}`;
