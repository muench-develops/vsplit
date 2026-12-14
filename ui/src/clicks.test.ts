import { describe, expect, it } from "vitest";
import { clickList } from "./clicks";

const report = (times: number[]) => ({ clicks: times.map((time_s) => ({ time_s, strength_db: 30 })), count: times.length });

describe("clickList", () => {
  it("says when no click was found", () => {
    expect(clickList(report([]))).toEqual({ title: "keine Klicks gefunden", times: [], more: 0 });
  });

  it("lists every click of a short report", () => {
    expect(clickList(report([12.4, 63, 125.9]))).toEqual({
      title: "3 Klicks:",
      times: [
        { at: 12.4, label: "0:12" },
        { at: 63, label: "1:03" },
        { at: 125.9, label: "2:06" },
      ],
      more: 0,
    });
  });

  it("shows the first ten clicks and counts the rest", () => {
    const list = clickList(report(Array.from({ length: 15 }, (_, i) => i * 10)));
    expect(list.title).toBe("15 Klicks:");
    expect(list.times).toHaveLength(10);
    expect(list.times[9].label).toBe("1:30");
    expect(list.more).toBe(5);
  });

  it("counts clicks the core did not list", () => {
    expect(clickList({ clicks: report([1]).clicks, count: 1200 }).more).toBe(1199);
  });

  it("names a single click in the singular", () => {
    expect(clickList(report([1])).title).toBe("1 Klick:");
  });
});
