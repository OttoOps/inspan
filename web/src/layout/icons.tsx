const PATHS = {
  gate: "M8 1.8 14.2 8 8 14.2 1.8 8Z",
  blocker: "M8 2 14.5 13.5H1.5Z M8 6.5v3.2 M8 11.6v.1",
  clear: "M3 8.5 6.5 12 13 4.5",
  initiatives: "M3.5 14V2.5 M3.5 3h8l-1.8 2.8 1.8 2.7h-8",
  issues: "M8 2.2a5.8 5.8 0 1 0 0 11.6A5.8 5.8 0 0 0 8 2.2Z M8 7v2",
  prs: "M4.5 2.5v11 M4.5 5a2 2 0 1 0 0-.1 M11.5 13.5v-6a2.5 2.5 0 0 0-2.5-2.5H7.5 M9 3.3 7.4 5 9 6.7",
  collapse: "M4 10 8 6l4 4",
  expand: "M4 6l4 4 4-4",
  maximize: "M9.5 2.5h4v4 M13.5 2.5 9 7 M6.5 13.5h-4v-4 M2.5 13.5 7 9",
  restore: "M13.5 6.5h-4v-4 M9.5 6.5 14 2 M2.5 9.5h4v4 M6.5 9.5 2 14",
  rail: "M2.5 3h11v10h-11Z M6 3v10",
  reply: "M2.5 3.5h11v7.5h-6l-3 2.5V11h-2Z",
  dismiss: "M4 4l8 8 M12 4l-8 8",
  message: "M3.5 2.5h9v11h-9Z M5.8 5.5h4.4 M5.8 8h4.4 M5.8 10.5h2.6",
  report: "M3 13.5V2.5 M3 3h9.5v6.5H3",
} as const;

export type IconName = keyof typeof PATHS;

export function Icon({ name, small = false }: { name: IconName; small?: boolean }) {
  return (
    <svg className={small ? "ico ico-sm" : "ico"} viewBox="0 0 16 16" aria-hidden="true" focusable="false">
      <path d={PATHS[name]} />
    </svg>
  );
}
