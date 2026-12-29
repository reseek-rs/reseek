import { describe, expect, it } from "vitest";

import { TRANSFER_STATES, transfer } from "#lib/testing/fixtures.js";

import {
  FAILED_OUTCOMES,
  fillOf,
  isActive,
  isCancelable,
  isCanceled,
  isEnded,
  isFailed,
  isMoving,
  isQueued,
  isQueuedLocally,
  isQueuedRemotely,
  isRequested,
  isRetryable,
  isSucceeded,
  rowActions,
  stateChip,
  stateName,
  type TransferState
} from "./states";

describe("each state", () => {
  const holding = (predicate: (state: TransferState) => boolean) =>
    TRANSFER_STATES.filter(predicate);

  it("is waiting, moving or ended", () => {
    expect(holding(isRequested)).toEqual(["requested"]);
    expect(holding(isQueued)).toEqual(["queuedLocally", "queuedRemotely"]);
    expect(holding(isQueuedLocally)).toEqual(["queuedLocally"]);
    expect(holding(isQueuedRemotely)).toEqual(["queuedRemotely"]);
    expect(holding(isActive)).toEqual(["initializing", "inProgress"]);
    expect(holding(isMoving)).toEqual(["inProgress"]);
    expect(holding(isCancelable)).toEqual([
      "requested",
      "queuedLocally",
      "queuedRemotely",
      "initializing",
      "inProgress"
    ]);
    expect(holding(isEnded)).toEqual([
      "succeeded",
      "canceled",
      "timedOut",
      "errored",
      "rejected",
      "aborted"
    ]);
  });

  it("ended in success, a cancel or a failure", () => {
    expect(holding(isSucceeded)).toEqual(["succeeded"]);
    expect(holding(isCanceled)).toEqual(["canceled"]);
    expect(holding(isFailed)).toEqual(["timedOut", "errored", "rejected", "aborted"]);
    expect(holding(isRetryable)).toEqual([
      "canceled",
      "timedOut",
      "errored",
      "rejected",
      "aborted"
    ]);
    // the keys of the reports' per-outcome figures
    expect(FAILED_OUTCOMES).toEqual(["timedOut", "errored", "rejected", "aborted"]);
  });

  it("has a name, a chip and a fill", () => {
    const read = (state: TransferState) => {
      const t = transfer({ state, percentComplete: 40 });
      const chip = stateChip(t);
      return [stateName(state), chip.text, chip.tone, fillOf(t)];
    };
    expect(Object.fromEntries(TRANSFER_STATES.map((state) => [state, read(state)]))).toEqual({
      requested: ["Requested", "Requested", "neutral", "waiting"],
      queuedLocally: ["Queued", "Queued", "neutral", "waiting"],
      queuedRemotely: ["Queued", "Queued", "neutral", "waiting"],
      initializing: ["Initializing", "Initializing", "info", "waiting"],
      inProgress: ["In progress", "40%", "accent", "moving"],
      succeeded: ["Succeeded", "Succeeded", "success", "done"],
      canceled: ["Canceled", "Canceled", "danger", null],
      timedOut: ["Timed out", "Timed out", "danger", "failed"],
      errored: ["Failed", "Failed", "danger", "failed"],
      rejected: ["Rejected", "Rejected", "danger", "failed"],
      aborted: ["Aborted", "Aborted", "danger", "failed"]
    });
  });
});

describe("the row menu", () => {
  it("offers per state what the download can take", () => {
    const enabled = (state: TransferState, localPath: string | null = null) =>
      Object.entries(rowActions(transfer({ state, localPath }), "download"))
        .filter(([, on]) => on)
        .map(([name]) => name);
    expect(enabled("queuedRemotely")).toEqual(["cancel", "remove", "pause", "queuePosition"]);
    expect(enabled("queuedLocally")).toEqual(["cancel", "remove", "pause", "reorder"]);
    // waiting for its user or a retry, it holds no place in the local queue to move
    for (const away of [{ waitingForUser: true }, { nextAttemptAt: "2026-11-14T10:00:00Z" }]) {
      const waiting = transfer({ state: "queuedLocally", ...away });
      expect(rowActions(waiting, "download").reorder).toBe(false);
    }
    expect(enabled("inProgress")).toEqual(["cancel", "remove", "pause"]);
    // a paused download waits here: it resumes, and holds its place out of the queue's order
    expect(
      Object.entries(rowActions(transfer({ state: "queuedLocally", paused: true }), "download"))
        .filter(([, on]) => on)
        .map(([name]) => name)
    ).toEqual(["cancel", "remove", "resume"]);
    expect(stateChip(transfer({ state: "queuedLocally", paused: true })).text).toBe("Paused");
    expect(enabled("succeeded", "/dl/a.flac")).toEqual([
      "open",
      "downloadToDevice",
      "openFolder",
      "copyLocalPath",
      "remove",
      "downloadAgain"
    ]);
    for (const state of ["canceled", "timedOut", "errored", "rejected", "aborted"] as const) {
      expect(enabled(state)).toEqual(["retry", "remove"]);
    }
  });

  it("offers deny for uploads not done and bump for queued ones", () => {
    const upload = (state: TransferState) =>
      rowActions(transfer({ state, direction: "upload" }), "upload");
    expect(upload("queuedLocally")).toMatchObject({
      bump: true,
      deny: true,
      retry: false,
      cancel: true
    });
    expect(upload("inProgress")).toMatchObject({ bump: false, deny: true });
    expect(upload("succeeded")).toMatchObject({ bump: false, deny: false, open: false });
  });
});

describe("state chips", () => {
  it("read the state, the place in the queue, the attempts and the reason", () => {
    expect(stateChip(transfer({ placeInQueue: 12 })).text).toBe("Queued (#12)");
    // a place the peer doesn't know comes as null
    expect(stateChip(transfer({ placeInQueue: null })).text).toBe("Queued");
    expect(stateChip(transfer({ state: "requested", attempts: 3 }))).toMatchObject({
      text: "Requested ×3",
      tone: "warning"
    });
    expect(
      stateChip(transfer({ state: "errored", exception: "Connection refused" }))
    ).toMatchObject({
      text: "Failed: Connection refused",
      tone: "danger",
      title: "Connection refused"
    });
    expect(stateChip(transfer({ state: "timedOut" })).text).toBe("Timed out");
    // its user is offline: it waits for them, its tries not counting meanwhile
    expect(
      stateChip(
        transfer({
          state: "queuedLocally",
          waitingForUser: true,
          exception: "The user is offline"
        })
      )
    ).toEqual({
      text: "Waiting for user",
      tone: "neutral",
      title: "Starts again when they're back online"
    });
    // rounded down, so a file a hair short of done never reads 100%
    expect(stateChip(transfer({ state: "inProgress", percentComplete: 99.6 })).text).toBe("99%");
    const long = transfer({ state: "errored", exception: "x".repeat(200) });
    expect(stateChip(long).text).toMatch(/^Failed: x+\.\.\.$/);
  });

  it("say the outcome once when the reason names it too", () => {
    const failed = (state: TransferState, exception: string) =>
      stateChip(transfer({ state, exception })).text;
    expect(failed("rejected", "transfer rejected: Too many megabytes")).toBe(
      "Rejected: Too many megabytes"
    );
    expect(failed("timedOut", "Timed out waiting for the peer")).toBe(
      "Timed out waiting for the peer"
    );
    expect(failed("errored", "I/O error: disk full")).toBe("Failed: I/O error: disk full");
    // an abort's reason is only in the tooltip
    expect(stateChip(transfer({ state: "aborted", exception: "Size mismatch" }))).toMatchObject({
      text: "Aborted",
      title: "Size mismatch"
    });
  });
});

describe("a state this page does not know", () => {
  it("reads as its own words, in no stage, with nothing but remove offered", () => {
    const newer = "Paused" as TransferState;
    const predicates = [
      isRequested,
      isQueued,
      isQueuedLocally,
      isQueuedRemotely,
      isActive,
      isMoving,
      isCancelable,
      isEnded,
      isSucceeded,
      isCanceled,
      isFailed,
      isRetryable
    ];
    expect(predicates.filter((p) => p(newer))).toEqual([]);
    expect(stateName(newer)).toBe("Paused");
    // a key every object has is no state either
    expect(stateName("toString" as TransferState)).toBe("toString");
    const t = transfer({ state: newer });
    expect(stateChip(t)).toEqual({ text: "Paused", tone: "neutral", title: null });
    expect(fillOf(t)).toBe(null);
    for (const direction of ["download", "upload"] as const) {
      const enabled = Object.entries(rowActions({ ...t, paused: true }, direction))
        .filter(([, on]) => on)
        .map(([name]) => name);
      expect(enabled).toEqual(["remove"]);
    }
  });
});
