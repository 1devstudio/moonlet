import { afterEach, describe, expect, it, vi } from "vitest";

// What reaches the Mac, and whether the user was still typing when it went.
const sent: { method: string; params: unknown; typing: boolean }[] = [];
vi.mock("@desktop/lib/daemon", async (real) => ({
  ...(await real<typeof import("@desktop/lib/daemon")>()),
  rpc: (_host: string, method: string, params: unknown) => {
    sent.push({ method, params, typing: document.activeElement instanceof HTMLInputElement });
    return Promise.resolve(true);
  },
}));

const { answerQuestion } = await import("./answers");

afterEach(() => {
  sent.length = 0;
  document.body.innerHTML = "";
});

describe("answerQuestion", () => {
  it("closes the keyboard before the answer typed in Other… goes to the Mac", async () => {
    document.body.innerHTML = `<input placeholder="Other…" />`;
    document.querySelector("input")!.focus();

    await answerQuestion("mac-1", 7, "ask-1", { "Which database?": "SQLite, in memory" });

    expect(sent).toEqual([
      { method: "chat.permission", params: { id: 7, ask: "ask-1", decision: "allow", answers: { "Which database?": "SQLite, in memory" } }, typing: false },
    ]);
  });
});
