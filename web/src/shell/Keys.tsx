const BETWEEN = /(, | \/ | to | or |\+)/;
const LONE = new Set(["+", "/"]);

const Cap = ({ k }: { k: string }) => <kbd className="kbd">{k}</kbd>;

export function Keys({ of }: { of: string }) {
  if (LONE.has(of)) return <Cap k={of} />;
  return of.split(BETWEEN).map((part, i) =>
    i % 2 ? (
      <span key={i} className="kbd-join">
        {part}
      </span>
    ) : (
      <span key={i} className="kbd-chord">
        {part.split(" ").flatMap((k, n) => [n ? " " : null, <Cap key={n} k={k} />])}
      </span>
    ),
  );
}
