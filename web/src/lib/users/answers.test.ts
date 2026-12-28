import { describe, expect, it } from "vitest";

import { answersChange, answersDraft, withVariable } from "./answers";

describe("the draft of what a group's members are told", () => {
  it("keeps not set, none and a value apart", () => {
    const draft = answersDraft({
      description: "",
      picture: "/srv/me.jpg",
      upload_slots: "real",
      queue_length: 0,
      free_slot: "no",
      refusal_reason: "real"
    });
    expect(draft).toEqual({
      description: { choice: "none", text: "" },
      picture: { choice: "own", text: "/srv/me.jpg" },
      upload_slots: { choice: "real", text: "" },
      queue_length: { choice: "own", text: "0" },
      free_slot: { choice: "no", text: "" },
      upload_speed: { choice: "unset", text: "" },
      queue_place: { choice: "unset", text: "" },
      refusal_reason: { choice: "own", text: "real" }
    });
  });
});

describe("the change of what a group's members are told", () => {
  it("holds only what differs, null for what is no longer set", () => {
    const was = { description: "hi", upload_slots: 3, queue_length: 4, free_slot: "real" };
    const draft = answersDraft(was);
    expect(answersChange("jazz", was, draft, false)).toEqual({ changed: {}, picture: null });
    draft.description = { choice: "none", text: "hi" };
    draft.upload_slots = { choice: "unset", text: "3" };
    draft.queue_length = { choice: "real", text: "4" };
    draft.free_slot = { choice: "yes", text: "" };
    draft.upload_speed = { choice: "own", text: "0" };
    expect(answersChange("jazz", was, draft, false)).toEqual({
      changed: {
        description: "",
        upload_slots: null,
        queue_length: "real",
        free_slot: "yes",
        upload_speed: 0
      },
      picture: null
    });
  });

  it("leaves a picture's file to its own route, unless there is to be none", () => {
    const was = { picture: "/srv/me.jpg" };
    const draft = answersDraft(was);
    expect(answersChange("jazz", was, draft, true)).toEqual({ changed: {}, picture: "upload" });
    draft.picture.choice = "unset";
    expect(answersChange("jazz", was, draft, true)).toEqual({ changed: {}, picture: "remove" });
    draft.picture.choice = "none";
    expect(answersChange("jazz", was, draft, true)).toEqual({
      changed: { picture: "" },
      picture: null
    });
    const unset = answersDraft(null);
    unset.picture.choice = "own";
    expect(answersChange("jazz", null, unset, false)).toEqual({
      error: "Choose a profile picture"
    });
  });

  it.each([
    ["queue_place", "0", "Place in queue must be at least 1"],
    ["upload_slots", "2147483648", "Upload slots must be at most 2147483647"],
    ["upload_speed", "2097152", "Upload speed (KiB/s) must be at most 2097151"],
    ["queue_length", " ", "Queue length is empty"],
    ["refusal_reason", " ", "Limit message is empty"]
  ] as const)("refuses %s of '%s', as the daemon would", (key, text, error) => {
    const draft = answersDraft(null);
    draft[key] = { choice: "own", text };
    expect(answersChange("jazz", null, draft, false)).toEqual({ error });
  });
});

it("a variable goes in place of the selected text, the caret after it", () => {
  expect(withVariable("hi you!", "user", 3, 6)).toEqual({ text: "hi {{user}}!", caret: 11 });
});
