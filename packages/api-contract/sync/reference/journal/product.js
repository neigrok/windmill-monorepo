// Appendix A.3: the engine writes a page's text and ratings itself; the product judges the day alone.

import { Refusal } from "../server/admit.js";

const DAY_MS = 86_400_000;

export function isCalendarDay(day) {
  const [year, month, date] = day.split("-").map(Number);
  const leap = year % 4 === 0 && (year % 100 !== 0 || year % 400 === 0);
  const lengths = [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
  return year >= 1 && month >= 1 && month <= 12 && date >= 1 && date <= lengths[month - 1];
}

export class JournalProduct {
  constructor() {
    this.revisionsKept = { latestPerField: 10, latestPerScope: 500, bytesPerScope: 8_388_608, age: 90 * DAY_MS };
  }

  runCommand() {
    throw new Refusal("invalid");
  }

  check(ctx) {
    if (ctx.deltas.some((delta) => delta.t === "page" && !isCalendarDay(delta.id))) throw new Refusal("invalid");
    return [];
  }
}
