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

it("shows an option's Markdown as words in its tip and its Send box", () => {
  const options = ["Ship **now** on `main`", "[Deploy](https://a.example)", "[Deploy](https://b.example)"];
  const shown = ["Ship now on main", "Deploy (https://a.example)", "Deploy (https://b.example)"];
  function Answers() {
    const detail = useAnswerDetail({ options, why: { ...WHY, why: [null, null, null] }, live: true, confirmName: () => "Send it", announce: () => {}, home: () => null, onSend: () => {} });
    return (
      <>
        {options.map((o, i) => <button key={o} type="button" className="nc-clamp" {...detail.handlers(o)} onClick={(e) => detail.click(e, o)}>{`Answer ${i}`}</button>)}
        {detail.layer}
      </>
    );
  }
  render(<Answers />);
  for (const [i, said] of shown.entries()) {
    const answer = screen.getByRole("button", { name: `Answer ${i}` });
    fireEvent.pointerEnter(answer, { pointerType: "mouse" });
    expect(document.querySelector(".nc-tip-opt")).toHaveTextContent(said);
    fireEvent.pointerDown(answer, { pointerType: "touch" });
    fireEvent.click(answer, { detail: 1 });
    expect(screen.getByRole("dialog", { name: "Send it" }).querySelector(".nc-ok-opt")).toHaveTextContent(said);
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  }
});
