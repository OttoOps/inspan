import { useState, type ReactNode } from "react";
import { Icon } from "../layout/icons";
import { STAGES } from "../panes/journey";
import { Checks as JourneyChecks, Journey } from "../panes/Journey";
import { Mark } from "../panes/Mark";
import { age } from "../panes/needs";
import { RefText, RefTime } from "../panes/RefChip";
import { TicketLane } from "../panes/TimeTrack";
import type { TicketJourney, TicketStory } from "./model";

export function JourneyStrip({
  journey,
  prSlot,
  now,
  hasDecision,
}: {
  journey: TicketJourney;
  prSlot?: ReactNode;
  now: number;
  hasDecision: boolean;
}) {
  const ageText = journey.ageIso && Date.parse(journey.ageIso) ? age(journey.ageIso, now) : (journey.ageLocal ?? "");
  return (
    <div className="insp-journey" data-tone={journey.tone}>
      {hasDecision && !prSlot ? null : (
        <div className="insp-journey-top">
          <div className="insp-pills">
            {hasDecision ? null : <Mark state={journey.tone} word={journey.word} mins={journey.mins} pill />}
            {prSlot}
          </div>
          {ageText && !hasDecision ? (
            <span className="insp-journey-age num">
              {journey.silent ? <span className="insp-silent">silent</span> : null}
              <span>{ageText}</span>
            </span>
          ) : null}
        </div>
      )}
      <div className="insp-route" aria-label={`Stage: ${journey.stageLabel}`}>
        <Journey at={journey.stage} tone={journey.tone} />
        <ol className="insp-stops" aria-hidden="true">
          {STAGES.map((label, i) => (
            <li
              key={label}
              data-state={i < journey.stage ? "past" : i === journey.stage ? "now" : "next"}
              data-tone={i === journey.stage ? journey.tone : undefined}
            >
              {label}
            </li>
          ))}
        </ol>
      </div>
      {!hasDecision && journey.checks.length ? (
        <div className="insp-jchecks">
          <JourneyChecks list={journey.checks} />
        </div>
      ) : null}
    </div>
  );
}

export function StoryTimeline({
  story,
  now,
  latestBody,
  latestMeta,
}: {
  story: TicketStory;
  now: number;
  latestBody: ReactNode;
  latestMeta: ReactNode;
}) {
  const [expanded, setExpanded] = useState(false);
  const earlier = story.entries.slice(1);
  const showLane = story.steps.length > 0;
  const hasProse = story.entries.some((e) => !!e.text);
  return (
    <div className="insp-story">
      {showLane ? (
        <div className="insp-lane-box">
          <div className="insp-lane-ruler" aria-hidden="true">
            <span className="insp-lr-old">&gt;1h</span>
            <span className="insp-lr-ticks">
              <span>60m</span>
              <span>30m</span>
              <span>Now</span>
            </span>
          </div>
          <TicketLane
            steps={story.steps}
            windowStart={story.windowStart}
            windowEnd={story.windowEnd}
            visitX={null}
            now={now}
            n={hasProse ? earlier.length : 0}
            open={expanded}
            history={`${expanded ? "Hide" : "Show"} ${earlier.length} earlier ${earlier.length === 1 ? "event" : "events"}`}
            onFlip={() => setExpanded((v) => !v)}
          />
        </div>
      ) : null}

      {latestBody ? (
        <div className="insp-story-latest">
          {latestBody}
          {latestMeta}
        </div>
      ) : latestMeta ? (
        <div className="insp-story-latest">{latestMeta}</div>
      ) : null}

      {hasProse && earlier.length ? (
        <div className="insp-story-hist">
          {story.steps.length < 2 ? (
            <button type="button" className="insp-tog" aria-expanded={expanded} onClick={() => setExpanded((v) => !v)}>
              {expanded ? `Hide ${earlier.length} earlier` : `${earlier.length} earlier ${earlier.length === 1 ? "update" : "updates"}`}
            </button>
          ) : null}
          {expanded ? (
            <ol className="insp-events" aria-label="Earlier timeline events">
              {earlier.map((e) => (
                <li key={e.key} className="insp-ev" data-tone={e.tone}>
                  <span className="insp-ev-dot" aria-hidden="true" />
                  <div className="insp-ev-body">
                    <span className="insp-ev-head">
                      <span className="insp-ev-stage">{e.stage}</span>
                      {e.sub ? <span className="insp-ev-sub">{e.sub}</span> : null}
                      {e.iso || e.local ? (
                        <span className="insp-ev-at num">{e.iso && Date.parse(e.iso) ? age(e.iso, now) : e.local}</span>
                      ) : null}
                    </span>
                    {e.text ? (
                      <RefTime at={e.iso}>
                        <p className="insp-ev-txt">
                          <RefText text={e.text} />
                        </p>
                      </RefTime>
                    ) : null}
                  </div>
                </li>
              ))}
            </ol>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

export function FlowArrow({ dir }: { dir: "in" | "out" }) {
  return (
    <span className="insp-flow-ic" data-dir={dir} aria-hidden="true">
      <Icon name="chevron" small />
    </span>
  );
}
