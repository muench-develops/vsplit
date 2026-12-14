/** Closed SVG outline of `peaks` (0..1) mirrored around the middle, one x unit per peak. */
export function peaksPath(peaks: number[], height: number): string {
  if (peaks.length === 0) return "";
  const mid = height / 2;
  const half = peaks.map((p) => Math.min(Math.max(p, 0), 1) * mid);
  const top = half.map((h, x) => `${x} ${mid - h}`);
  const bottom = half.map((h, x) => `${x} ${mid + h}`).reverse();
  return `M${[...top, ...bottom].join("L")}Z`;
}

/** The stem of an output named `<title>_<stem>.<ext>` (core default naming), else "". */
export function stemOf(path: string): string {
  const name = path.split(/[\\/]/).pop() ?? "";
  const base = name.includes(".") ? name.slice(0, name.lastIndexOf(".")) : name;
  const underscore = base.lastIndexOf("_");
  return underscore < 0 ? "" : base.slice(underscore + 1);
}
