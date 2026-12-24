import { useContext, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { cardKey } from "../api/board";
import type { PlacedCard } from "../api/generated/PlacedCard";
import type { RunCard } from "../api/generated/RunCard";
import { DEFAULT_UNDO_SECS } from "../api/undo";
import { useOpenRun } from "../graph/RunDialog";
import { Icon } from "../layout/icons";
import { IconButton } from "../layout/IconButton";
import { useAnswerDetail, useAnswerWhy } from "../panes/AnswerDetail";
import { BehindLine, Checks, FateGlyph, useDecisionFacts, VerdictMark } from "../panes/Decision";
import { behindOf, fateOf } from "../panes/decisionFacts";
import { exceptionAction, ReviewException } from "../panes/ExceptionDecision";
import { canShowModal, useOpenFull } from "../panes/FullMessage";
import { useInspector } from "../panes/inspect";
import {
  age,
  answerable,
  answerText,
  cardName,
  cardOptions,
  choiceMeanings,
  decisionNote,
  decisionOf,
  dismissable,
  isFail,
  opensThread,
  optNo,
  optText,
  parseAsk,
  reviewChoices,
  safeUrl,
  tilePr,
} from "../panes/needs";
import { plain, plainWithUrls } from "../panes/markdown";
import { boardPrUrl, ThreadLink } from "../panes/NeedsYou";
import { RefText, RefTime } from "../panes/RefChip";
import { useBoard, useBoardStore } from "../store/react";
import { cardLabel, cardView, type Ctx } from "./model";
import { Btn, GoneContext, RefuseContext } from "./parts";

const UNDO_TICK_MS = 200;
const DRAIN: Keyframe[] = [{ transform: "scaleX(1)" }, { transform: "scaleX(0)" }];

function quote(s: string): string {
  return `\u201c${s}\u201d`;
}

function runTarget(run: RunCard) {
  return run.site && run.key
    ? ({ kind: "map", site: run.site, key: run.key } as const)
    : ({ kind: "epic", epic: run.epic } as const);
}

function runOpts(card: PlacedCard) {
  return {
    cardId: card.id,
    cardToken: card.token,
    ...(card.run?.project ? { project: card.run.project } : {}),
  };
}

function UndoCountdown({ until, ms, counting }: { until: number; ms: number; counting: boolean }) {
  const fill = useRef<HTMLSpanElement>(null);
  const secs = useRef<HTMLSpanElement>(null);
  useLayoutEffect(() => {
    const bar = fill.current;
    if (!bar) return;
    if (!counting || ms <= 0) {
      bar.style.transform = "scaleX(0)";
      return;
    }
    const left = () => Math.max(0, until - performance.now());
    const drain = typeof bar.animate === "function" ? bar.animate(DRAIN, { duration: ms, easing: "linear", fill: "both" }) : null;
    if (drain) drain.startTime = until - ms;
    const paint = () => {
      const l = left();
      if (!drain) bar.style.transform = `scaleX(${(l / ms).toFixed(3)})`;
      if (secs.current) secs.current.textContent = `${Math.ceil(l / 1000)}s`;
    };
    paint();
    const timer = setInterval(paint, UNDO_TICK_MS);
    return () => {
      clearInterval(timer);
      drain?.cancel();
    };
  }, [until, ms, counting]);
  return (
    <span className="nc-undo-bar" aria-hidden="true">
      <span className="nc-undo-track" aria-hidden="true">
        <span className="nc-undo-fill" ref={fill} />
      </span>
      {counting ? <span className="nc-undo-secs num" aria-hidden="true" ref={secs} /> : null}
    </span>
  );
}

export function FullMsgBtn({ c }: { c: PlacedCard }) {
  const open = useOpenFull();
  const { close } = useInspector();
  const key = cardKey(c);
  const live = useBoard((s) => !!s.board?.cards.some((x) => cardKey(x) === key));
  const gone = useContext(GoneContext);
  const refuse = useContext(RefuseContext);
  if (c.exception || (!live && !refuse)) return null;
  return (
    <IconButton
      icon="message"
      labelled
      label="Full message"
      name={`Full message for card ${cardLabel(c)}`}
      className="insp-btn insp-quiet"
      aria-haspopup="dialog"
      aria-disabled={gone || undefined}
      onClick={(e) => {
        if (gone) return refuse?.();
        if (canShowModal()) return open(key, e.currentTarget);
        close(false);
        open(key, null);
      }}
    />
  );
}

function choiceWord(word: string, options: readonly string[]) {
  return /^(retry|drop|merge|hold)$/.test(word) ? word[0]!.toUpperCase() + word.slice(1) : optText(word, options);
}

export interface DecisionCardProps {
  c: PlacedCard;
  inspected?: boolean;
  standalone?: boolean;
  refSlot?: ReactNode;
  footerSlot?: ReactNode;
  within?: boolean;
  ctx: Ctx;
  goCard(id: string): void;
  say(text: string): void;
}

export function DecisionCard({ c, inspected = false, standalone = false, refSlot, footerSlot, within = false, ctx, goCard, say }: DecisionCardProps) {
  const store = useBoardStore();
  const openFull = useOpenFull();
  const openRun = useOpenRun();
  const { close } = useInspector();
  const gone = useContext(GoneContext);
  const key = cardKey(c);
  const connection = useBoard((s) => s.connection);
  const live = useBoard((s) => !!s.board?.cards.some((x) => cardKey(x) === key));
  const send = useBoard((s) => s.sends.find((x) => x.key === key) ?? null);
  const undoSecs = useBoard((s) => s.board?.service.undoSecs || DEFAULT_UNDO_SECS);

  const root = useRef<HTMLDivElement>(null);
  const undoBtn = useRef<HTMLButtonElement>(null);
  const refocus = useRef<"undo" | "act" | null>(null);
  const [whole, setWhole] = useState(false);

  const k = cardView(c);
  const ask = useMemo(() => parseAsk(c, true), [c]);
  const pill = useMemo(() => tilePr(c), [c]);
  const decision = useMemo(() => {
    const url = pill?.tok && !pill.url ? boardPrUrl(ctx.board, { ...pill, tok: pill.tok }) : null;
    return decisionOf(c, pill, ctx.board.tree, url);
  }, [c, pill, ctx.board]);
  const facts = useDecisionFacts(c, decision.url, ctx.board.tree);
  const behind = useMemo(() => (within ? null : behindOf(c, ctx.fx, ctx.board.tree)), [within, c, ctx.fx, ctx.board.tree]);

  const offline = connection !== "live";
  const stale = gone || !live;
  const waiting = send !== null && send.phase !== "failed";
  const blocked = offline || waiting || stale;

  const options = answerable(c) ? cardOptions(stale ? { ...c, link: null } : c) : [];
  const showDismiss = !!c.loosePr && dismissable(c);
  const link = safeUrl(c.link);
  const name = cardName(c);
  const who = c.label ?? c.id;

  const review = reviewChoices(c, decision.target);
  const rawContext = decision.target ? decisionNote(c, ask, decision.target, ask.detail) : ask.detail;
  const pair = !c.escalation && !c.exception && !c.loosePr ? choiceMeanings(c, rawContext, decision.target) : null;
  const pairText = pair ? ` ${c.text.trim().split(/\r?\n/).slice(-2).join(" ")}` : "";
  const asked = pair && ask.ask.endsWith(pairText) ? ask.ask.slice(0, -pairText.length) : ask.ask;
  const choices = review ?? (pair && (pair.note !== ask.detail || asked !== ask.ask) ? pair : null);
  const headMatch = /\bat (?:head )?([0-9a-f]{7,40})\b/i.exec(c.text);
  const headSha = decision.sure && decision.change && headMatch ? headMatch[1]!.slice(0, 7) : null;
  const rawWhy = review?.issue ?? pair?.note ?? rawContext;
  const redundantGreen =
    facts.checks.some((x) => x.sign === "pass") &&
    /^checks are green\.?$/i.test(rawWhy.trim());
  const why = redundantGreen ? "" : rawWhy;

  const fates = options.map((o) => fateOf(c, o));
  const forked = new Set(fates).size > 1;
  const optionLabel = (o: string) =>
    isFail(c) && o === "drop" && /^Retry,? or drop the ticket\?$/i.test(ask.ask) ? "Drop ticket" : choiceWord(o, c.options);

  const optWhys = useAnswerWhy(options, c.text, stale ? null : c.handle, store.readMessage);
  const start = (kind: "answer" | "dismiss", text: string) => {
    if (blocked) return;
    if (kind === "answer" && c.run?.site && c.run.key && c.run.project && text.trim().toLowerCase() === "start run") {
      openRun(runTarget(c.run), null, runOpts(c));
      return;
    }
    setWhole(false);
    const pending = kind === "answer" ? store.answerCard(c, text) : store.dismissCard(c);
    if (!pending) return;
    refocus.current = "undo";
    const secs = `${undoSecs} ${undoSecs === 1 ? "second" : "seconds"}`;
    const doing = kind === "dismiss" ? `Dismissing ${c.id}` : `Sending ${quote(answerText(c, text))} to ${who}`;
    say(`${doing} in ${secs}. Undo to cancel.`);
  };

  const undo = () => {
    if (!store.undo(key)) return;
    refocus.current = "act";
    say(`Cancelled. Nothing was sent for ${c.id}.`);
  };

  useLayoutEffect(() => {
    const want = refocus.current;
    if (!want) return;
    refocus.current = null;
    if (want === "undo") undoBtn.current?.focus();
    else root.current?.querySelector<HTMLElement>(".insp-ans")?.focus();
  });

  const detail = useAnswerDetail({
    options,
    why: optWhys,
    live: !waiting && !stale,
    confirmName: (o) => `Send ${optText(o, c.options)} to ${name}`,
    announce: say,
    home: () => root.current,
    onSend: (o) => start("answer", o),
  });

  const ageText = age(c.at, ctx.now) || c.atLocal;
  const tone = k.mark === "fail" ? "fail" : k.mark === "idle" ? "quiet" : "need";
  const sent = send?.phase === "sent";
  const said = send ? answerText(c, send.text) : "";
  const what = !send
    ? ""
    : send.kind === "dismiss"
      ? `${sent ? "Dismissed" : "Dismissing"} ${c.id}`
      : `${sent ? "Sent" : "Sending"} ${quote(said)} to ${who}`;
  const undoName = !send ? "" : send.kind === "dismiss" ? `dismiss of ${c.id}` : `reply ${quote(said)} to ${c.id}`;

  const vague = decision.pre === "Your call on " && !!asked;
  const useChangeTarget = !review && !vague && decision.sure && decision.change && !!decision.target;
  const headline = c.exception ? exceptionAction(c.exception) : review?.question ?? (plain(asked) || (decision.sure ? decision.text : c.label || c.id));

  return (
    <RefTime at={c.at}>
      <div
        ref={root}
        className="insp-dc"
        data-tone={tone}
        data-inspected={inspected ? "true" : undefined}
        data-ready={facts.verdict.ready ? "" : undefined}
      >
        <div className="insp-dc-head">
          <span className="insp-dc-head-l">
            {facts.verdict.word !== k.word ? <span className="sr">{k.word}</span> : null}
            <VerdictMark verdict={facts.verdict} />
            {refSlot ? <span className="insp-dc-ref">{refSlot}</span> : null}
          </span>
          {ageText ? (
            <span className="insp-dc-wait num" title={c.atLocal || undefined}>
              {ageText}
            </span>
          ) : null}
        </div>

        <div className="insp-dc-copy">
          <p className="insp-dq">
            {useChangeTarget && decision.url ? (
              <>
                {decision.pre}
                <a className="insp-dc-pr" href={decision.url} target="_blank" rel="noopener noreferrer" aria-label={`Open ${decision.target}`}>
                  {decision.target}
                </a>
                {decision.post}
              </>
            ) : useChangeTarget ? (
              decision.text
            ) : (
              headline
            )}
            {headSha ? <span className="insp-dc-sha num">{`Head ${headSha}`}</span> : null}
          </p>
          {decision.sure ? null : (
            <p className="insp-dc-unsure">
              <Icon name="warning" small />
              <span>
                {decision.text} <span className="nc-target-see">See Full message.</span>
              </span>
            </p>
          )}
          {c.exception ? (
            <>
              <p className="insp-dc-why"><strong>Target</strong> <bdi>{decision.target}</bdi></p>
              {c.exception.scope.kind === "githubPush" ? <p className="insp-dc-why"><strong>Commit</strong> <code>{c.exception.scope.head}</code></p> : null}
              <p className="insp-dc-why"><strong>Why now</strong> <bdi>{plainWithUrls(c.exception.scope.reason)}</bdi></p>
            </>
          ) : why ? (
            <p className="insp-dc-why">
              <RefText text={why} />
            </p>
          ) : null}
          {facts.checks.length ? <Checks checks={facts.checks} /> : null}
        </div>

        {waiting && send ? (
          <div className="nc-sending insp-sending" data-phase={send.phase} data-fate={fateOf(c, send.text, send.kind)}>
            <FateGlyph fate={fateOf(c, send.text, send.kind)} />
            <button type="button" className="nc-what" aria-expanded={whole} data-open={whole ? "true" : undefined} onClick={() => setWhole((v) => !v)}>
              {sent ? `${what}. Waiting for the ticket.` : what}
            </button>
            {send.phase === "waiting" ? (
              <button ref={undoBtn} type="button" className="nc-btn nc-undo" aria-label={`Undo ${undoName}`} onClick={undo}>
                Undo
              </button>
            ) : null}
            <UndoCountdown until={send.until} ms={send.ms} counting={send.phase === "waiting"} />
          </div>
        ) : c.exception ? (
          <div className="insp-dc-opts">
            <ReviewException
              inspector
              request={c.exception}
              disabled={stale}
              onReview={(from) => {
                if (canShowModal()) return openFull(key, from);
                close(false);
                openFull(key, null);
              }}
            />
          </div>
        ) : options.length || showDismiss ? (
          <div className="insp-dc-opts" role="group" aria-label={`Answers for ${name}`}>
            {options.map((o, i) => {
              const fate = fates[i];
              const meaning = choices?.meanings[i];
              const readyMain = fate === "main" && facts.verdict.ready && !blocked;
              if (opensThread(c, o) && link) {
                return (
                  <ThreadLink key={o} href={link} label={`${optText(o, c.options)}, ${name}`} className="insp-ans" opt={optNo(c, o)} detail={detail.handlers(o)}>
                    <span className="nc-opt-text">{optionLabel(o)}</span>
                  </ThreadLink>
                );
              }
              return (
                <button
                  key={o}
                  type="button"
                  className="insp-ans"
                  data-opt={optNo(c, o)}
                  data-answer={o}
                  data-case={readyMain ? "ready" : undefined}
                  data-fate={fate}
                  data-meaning={meaning ? "" : undefined}
                  aria-label={`${optionLabel(o)}, reply to ${name}`}
                  aria-description={meaning}
                  aria-disabled={blocked ? "true" : undefined}
                  {...detail.handlers(o)}
                  onClick={(e) => {
                    if (blocked || !detail.click(e, o)) start("answer", o);
                  }}
                >
                  <span className="insp-ans-top">
                    {forked && fate ? <FateGlyph fate={fate} /> : null}
                    <span className="nc-opt-text">{optionLabel(o)}</span>
                  </span>
                  {meaning ? <span className="insp-ans-sub">{meaning}</span> : null}
                </button>
              );
            })}
            {showDismiss ? (
              <button
                type="button"
                className="insp-ans"
                data-fate="dismiss"
                aria-label={`Dismiss ${name}`}
                aria-disabled={blocked ? "true" : undefined}
                onClick={() => start("dismiss", "")}
              >
                <span className="insp-ans-top">
                  <FateGlyph fate="dismiss" />
                  <span className="nc-opt-text">Dismiss</span>
                </span>
              </button>
            ) : null}
          </div>
        ) : null}

        {send?.phase === "failed" && send.error ? (
          <p className="insp-dc-err" role="alert">
            {send.error}
          </p>
        ) : null}

        {behind || footerSlot || !standalone ? (
          <div className="insp-dc-foot">
            {behind ? (
              <div className="insp-dc-behind">
                <BehindLine behind={behind} broken={isFail(c)} />
              </div>
            ) : null}
            {footerSlot ? (
              <div className="insp-cacts">{footerSlot}</div>
            ) : !standalone ? (
              <div className="insp-cacts">
                <Btn className="insp-btn insp-quiet" label={`Go to card ${cardLabel(c)} in Needs you`} onClick={() => goCard(c.id)}>
                  Go to card
                </Btn>
                <FullMsgBtn c={c} />
              </div>
            ) : null}
          </div>
        ) : null}
        {detail.layer}
      </div>
    </RefTime>
  );
}
