import { useContext } from "react";
import { HapticsContext } from "../layout/haptics";
import { Icon } from "../layout/icons";
import { UndoCountdown } from "../layout/UndoCountdown";
import { useBoard, useBoardStore } from "../store/react";

function reveal(action: HTMLDivElement | null) {
  action?.scrollIntoView?.({ block: "nearest" });
}

export function SwipeUndo() {
  const store = useBoardStore();
  const haptics = useContext(HapticsContext);
  const swipes = useBoard(s => s.swipes);
  if (!swipes.length) return null;
  const newest = swipes.findLast(s => "sending" in s && !s.sending);
  return (
    <div className="swipe-dock" aria-label="Triage actions" role="region">
      {swipes.map(s => "error" in s ? (
        <div className="swipe-error" key={s.key}>
          <span role="alert">{s.error}</span>
          <button type="button" aria-label="Close swipe message" onClick={() => store.cancelSwipe(s.key)}><Icon name="dismiss" /></button>
        </div>
      ) : (
        <div className="swipe-undo" key={s.key} ref={s === newest ? reveal : undefined}>
          <span role="status">{s.label}</span>
          {!s.sending && (
            <>
              <UndoCountdown until={s.until} ms={s.ms} counting />
              <button type="button" aria-label={"Undo " + s.label} onClick={e => {
                if (store.cancelSwipe(s.key) && (e.nativeEvent as PointerEvent).pointerType === "touch") haptics?.play?.("select");
              }}>
                <Icon name="replyArrow" /> Undo
              </button>
            </>
          )}
        </div>
      ))}
    </div>
  );
}
