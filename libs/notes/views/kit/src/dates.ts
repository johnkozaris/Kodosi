import { language, say } from "@notes/words";

export type DateRange = "all" | "today" | "week" | "month" | "older";

const pad = (value: number) => String(value).padStart(2, "0");

export function dayOf(date: Date): string {
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

export function dateOf(day: string): Date {
  const [year, month, date] = day.split("-").map(Number);
  return new Date(year ?? 1970, (month ?? 1) - 1, date ?? 1, 12);
}

export function later(day: string, days: number): string {
  const date = dateOf(day);
  date.setDate(date.getDate() + days);
  return dayOf(date);
}

export function mondayOf(day: string): string {
  return later(day, -((dateOf(day).getDay() + 6) % 7));
}

function daysAgo(timestamp: number, todayDay: string): number {
  if (timestamp <= 0) return 99999;
  const itemDay = dayOf(new Date(timestamp));
  const diff = dateOf(todayDay).getTime() - dateOf(itemDay).getTime();
  return Math.round(diff / 86_400_000);
}

export function dateBucket(timestamp: number, todayDay: string): string {
  if (timestamp <= 0) return "older";
  const ago = daysAgo(timestamp, todayDay);
  if (ago <= 0) return "today";
  if (ago === 1) return "yesterday";
  if (ago <= 7) return "week";
  if (ago <= 30) return "month";
  const date = new Date(timestamp);
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}`;
}

export function bucketLabel(bucket: string): string {
  switch (bucket) {
    case "pinned":
      return say("Pinned");
    case "today":
      return say("Today");
    case "yesterday":
      return say("Yesterday");
    case "week":
      return say("Previous 7 Days");
    case "month":
      return say("Previous 30 Days");
    case "older":
      return say("Earlier");
    default:
      return monthLabel(dateOf(`${bucket}-15`));
  }
}

export function matchesDateRange(timestamp: number, range: DateRange, todayDay: string): boolean {
  if (range === "all") return true;
  if (timestamp <= 0) return range === "older";
  const ago = daysAgo(timestamp, todayDay);
  switch (range) {
    case "today":
      return ago <= 0;
    case "week":
      return ago >= 0 && ago <= 7;
    case "month":
      return ago >= 0 && ago <= 30;
    case "older":
      return ago > 30;
  }
}

const formats = new Map<string, Intl.DateTimeFormat>();
let locale: string | undefined;

/** Takes how the person writes dates: the language of the app, with the region and the clock of the device. */
export function writeDates(as: string | undefined): void {
  locale = as;
}

function formatter(options: Intl.DateTimeFormatOptions): Intl.DateTimeFormat {
  const key = JSON.stringify(options);
  const known = formats.get(key) ?? new Intl.DateTimeFormat(locale ?? language(), options);
  formats.set(key, known);
  return known;
}

/** A date as the person writes it. */
export function format(date: Date, options: Intl.DateTimeFormatOptions): string {
  return formatter(options).format(date);
}

/** The days from one to another as the person writes them. */
export function formatDays(first: string, last: string): string {
  return formatter({ dateStyle: "medium" }).formatRange(dateOf(first), dateOf(last));
}

export function formatShortTime(timestamp: number, todayDay: string): string {
  if (timestamp <= 0) return "";
  const date = new Date(timestamp);
  const ago = daysAgo(timestamp, todayDay);
  if (ago <= 0) return format(date, { hour: "2-digit", minute: "2-digit" });
  if (ago === 1) return say("Yesterday");
  if (ago <= 6) return format(date, { weekday: "long" });
  return format(date, { day: "2-digit", month: "2-digit", year: "numeric" });
}

export function formatFullDateTime(timestamp: number): string {
  if (timestamp <= 0) return "";
  return format(new Date(timestamp), { dateStyle: "medium", timeStyle: "short" });
}

export function formatDayHeading(day: string) {
  const date = dateOf(day);
  return {
    number: String(date.getDate()),
    monthShort: format(date, { month: "short" }).replace(/\.$/, "").toUpperCase(),
    weekday: format(date, { weekday: "long" }),
    weekdayShort: format(date, { weekday: "short" }),
    month: monthLabel(date),
  };
}

interface CalendarCell {
  readonly day: string;
  readonly num: number;
  readonly inMonth: boolean;
}

export function monthLabel(month: Date): string {
  return format(month, { month: "long", year: "numeric" });
}

export function weekdayLetters(): string[] {
  const monday = new Date(2024, 0, 1, 12);
  return Array.from({ length: 7 }, (_, at) =>
    format(new Date(monday.getTime() + at * 86_400_000), { weekday: "narrow" }),
  );
}

/** The whole weeks that a month is in. */
export function monthGrid(month: Date): CalendarCell[] {
  const [year, index] = [month.getFullYear(), month.getMonth()];
  const before = (new Date(year, index, 1, 12).getDay() + 6) % 7;
  const days = new Date(year, index + 1, 0, 12).getDate();
  return Array.from({ length: Math.ceil((before + days) / 7) * 7 }, (_, at) => {
    const date = new Date(year, index, 1 - before + at, 12);
    return { day: dayOf(date), num: date.getDate(), inMonth: date.getMonth() === index };
  });
}
