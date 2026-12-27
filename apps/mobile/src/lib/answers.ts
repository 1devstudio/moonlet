// Answering asks from the phone (X40): tool permissions, plans and terminal
// reads, behind Face ID when the user wants it.

import { DaemonError, rpc } from "@desktop/lib/daemon";
import { type PlanChoice, planAnswer } from "@desktop/lib/chat";
import { M } from "@desktop/lib/protocol";
import { changeSetupCommand, dropSetup, refreshSetups, useApp } from "./app";
import { setupAnswer, setupError } from "./setups";
import { needsFaceId } from "./cards";
import { sendFor } from "./held";
import { closeKeyboard } from "./keyboard";
import { confirmWithFaceId, tap } from "./native";

async function gate(answer: Parameters<typeof needsFaceId>[0], reason: string): Promise<boolean> {
  if (!needsFaceId(answer, useApp.getState().settings.faceId)) return true;
  return confirmWithFaceId(reason);
}

/** Asks for Face ID when `kind` needs it, sends the answer, and taps. The
 *  keyboard closes first: the card with the field typed in goes once the
 *  answer is sent, and iOS would leave the page moved up (keyboard.ts). */
async function answer(kind: Parameters<typeof needsFaceId>[0], reason: string, send: () => Promise<unknown>, feel: "success" | "warning"): Promise<boolean> {
  closeKeyboard();
  if (!(await gate(kind, reason))) return false;
  await send();
  void tap(feel);
  return true;
}

/** Allow, Always or Deny a tool; `message` tells the agent why on Deny. */
export const answerAsk = (host: string, terminal: number, ask: string, decision: "allow" | "always" | "deny", message?: string) =>
  answer(decision, "Allow the agent to use this tool", () => permit(host, terminal, { id: terminal, ask, decision, ...(message ? { message } : {}) }), decision === "deny" ? "warning" : "success");

/** Answers a channel's Ask or Blocker (X147), which only steers a teammate. */
export const answerPost = (host: string, id: string, post: string, said: { option: string } | { text: string }) => answer("question", "", () => rpc(host, M.channelAnswer, { id, post, ...said }), "success");

/** Approves or rejects a teammate's proposed Decision. */
export const decidePost = (host: string, id: string, post: string, approve: boolean) => answer(approve ? "approve" : "deny", "Approve this decision", () => rpc(host, M.channelDecide, { id, post, approve }), approve ? "success" : "warning");

/** Answers an ask of chat `terminal`: held and sent again when the central
 * host refuses it unsent for a session whose member is away (X73). */
const permit = (host: string, terminal: number, params: Record<string, unknown>) => sendFor(host, terminal, M.chatPermission, params, "answer");

/** A plan choice (X20, X24). Feedback must not be empty. */
export async function answerPlan(host: string, terminal: number, ask: string, choice: PlanChoice, feedback = ""): Promise<boolean> {
  const params = planAnswer(choice, feedback, "auto");
  if (!params) return false;
  return answer(choice === "keepPlanning" ? "feedback" : "approve", "Start the agent on its plan", () => permit(host, terminal, { id: terminal, ask, ...params }), "success");
}

/** Answers Claude's questions (`AskUserQuestion`), without Face ID. */
export const answerQuestion = (host: string, terminal: number, ask: string, answers: Record<string, string>) =>
  answer("question", "Answer the agent's question", () => permit(host, terminal, { id: terminal, ask, decision: "allow", answers }), "success");

/** Answers an agent's request to read a terminal (X31). */
export const answerRead = (host: string, requestId: number, allow: boolean) =>
  answer(allow ? "read" : "deny", "Share the terminal's output with the agent", () => rpc(host, M.terminalReadAnswer, { request_id: requestId, allow, remember: false }), allow ? "success" : "warning");

/** Runs or skips a copy's setup on its Mac (X60, X62). A refusal says why,
 * and the routing copies waiting are read again, as one may have changed. */
export const answerSetup = (host: string, hostLabel: string, copy: string, command: string, runIt: boolean) =>
  answer(
    runIt ? "setup" : "deny",
    "Run this setup on the Mac",
    async () => {
      const { method, params } = setupAnswer(copy, command, runIt);
      try {
        await rpc(host, method, params);
      } catch (e) {
        // The card asks about the command the Mac has now, for the user to check.
        if (e instanceof DaemonError && e.code === "setup_changed") changeSetupCommand(host, copy, e.message);
        else void refreshSetups(host);
        throw new Error(setupError(e, hostLabel));
      }
      dropSetup(host, copy);
    },
    runIt ? "success" : "warning",
  );
