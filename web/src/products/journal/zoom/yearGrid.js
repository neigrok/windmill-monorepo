// Every month from the first thing written to the last, each day a cell. Pure over the pages: no dates
// invented, no today assumed. Oldest month first.

function daysInMonth(year, month) {
  return new Date(year, month, 0).getDate();   // month is 1-based; day 0 rolls back to the last of it
}

export function buildYear(pages) {
  const written = new Set(pages.map((page) => page.day));
  if (written.size === 0) return [];

  const ordered = [...written].sort();
  const [firstYear, firstMonth] = ordered[0].split('-').map(Number);
  const [lastYear, lastMonth] = ordered[ordered.length - 1].split('-').map(Number);
  const months = [];
  let year = firstYear;
  let month = firstMonth;
  while (year < lastYear || (year === lastYear && month <= lastMonth)) {
    const key = `${year}-${String(month).padStart(2, '0')}`;
    const days = [];
    for (let day = 1; day <= daysInMonth(year, month); day++) {
      const date = `${key}-${String(day).padStart(2, '0')}`;
      days.push({ date, written: written.has(date) });
    }
    months.push({ key, year, month, days });
    month += 1;
    if (month > 12) { month = 1; year += 1; }
  }
  return months;
}
