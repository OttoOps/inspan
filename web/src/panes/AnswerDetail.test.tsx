import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { Leaving } from "../layout/leaving";
import { useAnswerDetail, type AnswerWhy } from "./AnswerDetail";

const OPTION = "merge";
const WHY: AnswerWhy = { why: ["Merges the pull request."], pending: false, failed: false, load: () => {}, prefetch: () => {} };

function Answer() {
  const detail = useAnswerDetail({ options: [OPTION], why: WHY, live: true, confirmName: (o) => `Send ${o}`, announce: () => {}, home: () => null, onSend: () => {} });
  return (
    <>
      <button type="button" className="nc-clamp" {...detail.handlers(OPTION)} onClick={(e) => detail.click(e, OPTION)}>
        {OPTION}
      </button>
      {detail.layer}
    </>
  );
}

const page = (leaving: boolean) => (
  <Leaving.Provider value={leaving}>
    <Answer />
  </Leaving.Provider>
);

it("drops an answer's tip and its Send box for good when the drawer around them starts to leave", () => {
  const { rerender } = render(page(false));
  const answer = screen.getByRole("button", { name: OPTION });
  fireEvent.pointerEnter(answer, { pointerType: "mouse" });
  expect(screen.getByRole("tooltip")).toHaveTextContent("Merges the pull request.");
  rerender(page(true));
  expect(screen.queryByRole("tooltip")).toBeNull();

  rerender(page(false));
  expect(screen.queryByRole("tooltip")).toBeNull();

  fireEvent.pointerDown(answer, { pointerType: "touch" });
  fireEvent.click(answer, { detail: 1 });
  expect(screen.getByRole("dialog", { name: "Send merge" })).toBeVisible();
  rerender(page(true));
  expect(screen.queryByRole("dialog")).toBeNull();
  rerender(page(false));
  expect(screen.queryByRole("dialog")).toBeNull();
});
