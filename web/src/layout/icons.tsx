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
  overview: "M2.5 2.5h4.5v4.5h-4.5Z M9 2.5h4.5v4.5H9Z M2.5 9h4.5v4.5h-4.5Z M9 9h4.5v4.5H9Z",
  labels: "M1.75 5.75h4.5v4.5h-4.5Z M8.5 6.25h5.75 M8.5 9.75h3.75",
  themeSystem: "M8 2.25a5.75 5.75 0 1 0 0 11.5a5.75 5.75 0 1 0 0-11.5Z M8 2.25v11.5 M8 5h2.6 M8 8h3.5 M8 11h2.6",
  themeLight: "M8 5a3 3 0 1 0 0 6a3 3 0 1 0 0-6Z M8 1.5V3 M8 13v1.5 M1.5 8H3 M13 8h1.5 M3.4 3.4l1 1 M11.6 11.6l1 1 M12.6 3.4l-1 1 M4.4 11.6l-1 1",
  themeDark: "M13.5 9.6A5.75 5.75 0 1 1 6.4 2.5a4.6 4.6 0 0 0 7.1 7.1Z",
  settings: "M6.6 1.5h2.8l.4 1.9 1.5.9 1.8-.7 1.4 2.5-1.4 1.2v1.4l1.4 1.2-1.4 2.5-1.8-.7-1.5.9-.4 1.9H6.6l-.4-1.9-1.5-.9-1.8.7-1.4-2.5 1.4-1.2V7.3L1.5 6.1l1.4-2.5 1.8.7 1.5-.9Z M10 8a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z",
  keyboard: "M3 4h10a1.5 1.5 0 0 1 1.5 1.5v5A1.5 1.5 0 0 1 13 12H3a1.5 1.5 0 0 1-1.5-1.5v-5A1.5 1.5 0 0 1 3 4Z M4.5 7h1 M7.5 7h1 M10.5 7h1 M5 9.5h6",
  update: "M8 1.75a6.25 6.25 0 1 0 0 12.5a6.25 6.25 0 1 0 0-12.5Z M8 11V5 M5.5 7.5 8 5l2.5 2.5",
  warning: "M8 1.75 14.75 13.5H1.25Z M8 6v3.5 M8 11.25v.5",
  editLayout: "M2.5 2.5h11v11h-11Z M2.5 6.5h11 M7 6.5v7",
  chevron: "M4 6l4 4 4-4",
  queue: "M2.5 3.5h11 M2.5 8h11 M2.5 12.5h7",
  graph: "M4 4a1.5 1.5 0 1 0 0-.1 M12 4a1.5 1.5 0 1 0 0-.1 M8 12a1.5 1.5 0 1 0 0-.1 M5.2 4h5.6 M4.8 5.3 7.2 10.7 M11.2 5.3 8.8 10.7",
  runs: "M3 3.5l4 4.5-4 4.5 M9 12.5h4.5",
  routing: "M2.5 8h4 M6.5 8 13 3.5 M6.5 8 13 12.5 M10.8 3.2 13 3.5l-.5 2.2 M10.8 12.8l2.2-.3-.5-2.2",
  activity: "M1.5 8h3l2-4.5 3 9 2-4.5h3",
  finished: "M2.5 3h11v3h-11Z M3.5 6v7h9V6 M6.5 9h3",
  newIssues: "M2.5 9.5 4.3 3h7.4l1.8 6.5v4h-11Z M2.5 9.5h3.2l1 1.5h2.6l1-1.5h3.2",
  mic: "M8 1.5a2.5 2.5 0 0 1 2.5 2.5v3a2.5 2.5 0 0 1-5 0V4A2.5 2.5 0 0 1 8 1.5Z M3 7.5a5 5 0 0 0 10 0 M8 12.5v2",
  stop: "M5 3.5h6a1.5 1.5 0 0 1 1.5 1.5v6a1.5 1.5 0 0 1-1.5 1.5H5A1.5 1.5 0 0 1 3.5 11V5A1.5 1.5 0 0 1 5 3.5Z",
  ask: "M2.5 3.5h11v7.5h-6l-3 2.5V11h-2Z",
  discuss: "M5.5 5.5v-3h8v6h-2 M2.5 5.5h8v6H6l-2.5 2v-2h-1Z M5.2 8.5h.1 M8 8.5h.1",
  launch: "M8 3v10 M3 8h10",
  pause: "M5.5 3.5v9 M10.5 3.5v9",
  resume: "M5 3.2 12.5 8 5 12.8Z",
  close: "M8 2.2a5.8 5.8 0 1 0 0 11.6A5.8 5.8 0 0 0 8 2.2Z M5.9 5.9l4.2 4.2 M10.1 5.9l-4.2 4.2",
  retry: "M13 8a5 5 0 1 1-1.5-3.55 M12 1.8v3h-3",
  drop: "M2.8 4.5h10.4 M6.3 4.5V2.7h3.4v1.8 M4.3 4.5l.7 8.8h6l.7-8.8",
  more: "M3.6 8h.1 M8 8h.1 M12.4 8h.1",
  open: "M9 2.5h4.5V7 M13.5 2.5 7.5 8.5 M11.5 9.5v4h-9v-9h4",
} as const;

export type IconName = keyof typeof PATHS;

export function Icon({ name, small = false }: { name: IconName; small?: boolean }) {
  return (
    <svg className={small ? "ico ico-sm" : "ico"} viewBox="0 0 16 16" aria-hidden="true" focusable="false">
      <path d={PATHS[name]} />
    </svg>
  );
}
