import { describe, expect, it } from "vitest";

import type { Schemas } from "#lib/api/client.js";

import {
  groupChoices,
  audienceOf,
  buddyBadge,
  chosenGroups,
  deletePatch,
  groupPatch,
  type GroupForm,
  rulesDraft,
  movedIn,
  nameProblem,
  settingNames,
  settingsText,
  notSetBy,
  uploadDraft,
  uploadOf,
  uploadsText,
  type Upload,
  whoIn,
  withAudience,
  withGroup,
  withoutGroup,
  withShares
} from "./groups";

describe("who sees each share", () => {
  const map = { Rare: ["buddies"], private: ["jazz", "family"] };

  it("is looked up and replaced by alias in any case", () => {
    expect(audienceOf(map, "RARE")).toEqual(["buddies"]);
    expect(audienceOf(map, "music")).toBeNull();
    expect(withAudience(map, "rare", ["jazz"])).toEqual({
      private: ["jazz", "family"],
      rare: ["jazz"]
    });
    expect(withAudience(map, "PRIVATE", null)).toEqual({ Rare: ["buddies"] });
  });

  it("follows a group's shares, a share everyone saw becoming the group's alone", () => {
    expect(withShares(map, "jazz", ["rare", "music"])).toEqual({
      Rare: ["buddies", "jazz"],
      private: ["family"],
      music: ["jazz"]
    });
  });
});

describe("the order of the groups", () => {
  it("moves one group up or down past the others", () => {
    const order = ["a", "b", "c", "d"];
    expect(movedIn(order, 3, 1)).toEqual(["a", "d", "b", "c"]);
    expect(movedIn(order, 0, 2)).toEqual(["b", "c", "a", "d"]);
    expect(movedIn(order, 1, 1)).toEqual(order);
  });
});

describe("group names", () => {
  it("are short words that no other group has", () => {
    expect(nameProblem("close-friends", ["jazz"])).toBeNull();
    expect(nameProblem("", [])).not.toBeNull();
    expect(nameProblem("Close friends", [])).not.toBeNull();
    expect(nameProblem("x".repeat(33), [])).not.toBeNull();
    // a name the configuration ships with is free once its group is gone
    expect(nameProblem("buddies", ["jazz"])).toBeNull();
    expect(nameProblem("jazz", ["jazz"])).not.toBeNull();
  });
});

describe("a user's groups", () => {
  const inGroup = (
    name: string,
    rules: Schemas["GroupRule"][],
    defined = true
  ): Schemas["UserGroup"] => ({
    name,
    rules,
    defined,
    uploadSettings: false,
    blockedFrom: []
  });

  it("are chosen where they were put in by hand, whatever else puts them there", () => {
    const chosen = chosenGroups([
      inGroup("privileged", ["privileged"]),
      inGroup("buddies", ["buddies", "manual"]),
      inGroup("jazz", ["manual"]),
      inGroup("nordic", ["countries"]),
      inGroup("gone", ["manual"], false)
    ]);
    expect(chosen).toEqual(["buddies", "jazz", "gone"]);
    expect(withGroup(chosen, "jazz")).toEqual(chosen);
    expect(withGroup(chosen, "bop")).toEqual([...chosen, "bop"]);
    expect(withoutGroup(chosen, "gone")).toEqual(["buddies", "jazz"]);
  });

  it("say a buddy is one only where a buddy rule alone put them in the queue", () => {
    const badge = (rules: Schemas["GroupRule"][]) =>
      buddyBadge({
        buddy: { notifyPresence: false },
        groups: [inGroup("pals", rules)],
        uploads: {
          queueGroup: "pals",
          slots: null,
          speedLimitGroup: "pals",
          speedLimit: null,
          limits: []
        }
      });
    expect(badge(["buddies"])).toBe(false);
    expect(badge(["manual"])).toBe(true);
    expect(badge(["buddies", "manual"])).toBe(true);
  });
});

describe("a group's upload settings", () => {
  const upload = {
    strategy: "firstinfirstout",
    slots: 0,
    speed_limit: null,
    limits: {
      queued: { files: null, megabytes: 500, failures: null },
      daily: { files: 0, megabytes: null, failures: null },
      weekly: { files: null, megabytes: null, failures: 3 }
    }
  };

  it("come back from their draft whole, not set apart from no limit", () => {
    expect(uploadOf(uploadDraft(upload))).toEqual({ upload });
    const unset = uploadOf(uploadDraft(null));
    expect(unset).toEqual({
      upload: {
        strategy: null,
        slots: null,
        speed_limit: null,
        limits: Object.fromEntries(
          ["queued", "daily", "weekly"].map((w) => [
            w,
            { files: null, megabytes: null, failures: null }
          ])
        )
      }
    });
  });

  it("name the slots of the queue a user waits in", () => {
    const queue = (slots: number | null) =>
      uploadsText({ queueGroup: "jazz", slots, speedLimitGroup: "default", limits: [] }).split(
        " · "
      )[0];
    expect([null, 1].map(queue)).toEqual(["Queue: jazz (every slot)", "Queue: jazz (1 slot)"]);
  });

  it("refuse a number a person can fix before saving", () => {
    expect(uploadOf({ ...uploadDraft(null), slots: "-1" })).toEqual({
      error: "Upload slots must be at least 0"
    });
    expect(uploadOf({ ...uploadDraft(null), speed_limit: "2.5" })).toHaveProperty("error");
  });

  it("say what they set and nothing of what they leave to others", () => {
    expect(settingsText(upload)).toEqual([
      "First in, first out",
      "Every slot",
      "Queued 500 MB",
      "No daily file limit",
      "Weekly 3 failures"
    ]);
    expect(settingsText({})).toEqual([]);
    const none = { files: 0, megabytes: 0, failures: 0 };
    const limits = { queued: none, daily: none, weekly: none };
    expect(settingsText({ slots: 0, limits })).toEqual(["Every slot", "No per-user limits"]);
    expect(notSetBy(settingNames(upload), { slots: 2, limits: { daily: { files: 5 } } })).toEqual([
      "queue order",
      "queued size limit",
      "weekly failure limit"
    ]);
  });
});

describe("the options a group's save writes", () => {
  const values = {
    transfers: {
      group_order: ["buddies", "jazz", "few"],
      groups: {
        jazz: { color: "teal", upload: null, answers: { description: "hi" } },
        buddies: { buddies: true, upload: { slots: 0, speed_limit: 0 } },
        few: {
          color: "orange",
          shares_fewer_than: { files: 1, directories: 1 },
          upload: { limits: { daily: { files: 10 } } }
        },
        default: { color: "blue", upload: { slots: 2 } }
      }
    },
    shares: { visible_to: { Rare: ["jazz"], live: ["jazz", "buddies"] } }
  };
  const form = (fields: Partial<GroupForm>): GroupForm => ({
    from: "jazz",
    name: "jazz",
    color: "teal",
    draft: uploadDraft(null),
    seen: ["Rare", "live"],
    rules: rulesDraft({}),
    blockedFrom: [],
    answers: {},
    ...fields
  });
  const written = (patch: ReturnType<typeof groupPatch>) => {
    if ("error" in patch) throw new Error(patch.error);
    return patch;
  };
  /** The groups a save writes */
  const groupsIn = (patch: ReturnType<typeof groupPatch>) =>
    written(patch).set["transfers.groups"] as Record<string, Upload>;

  it("takes a renamed group's name into the order and the shares", () => {
    const patch = written(groupPatch(values, form({ name: "swing" })));
    expect(patch.set["transfers.group_order"]).toEqual(["buddies", "swing", "few"]);
    expect(patch.set["shares.visible_to"]).toEqual({ Rare: ["swing"], live: ["buddies", "swing"] });
    expect(Object.keys(groupsIn(patch)).toSorted()).toEqual(["buddies", "default", "few", "swing"]);
    expect(patch.hidden).toEqual([]);
  });

  it("writes a group whole, null for what it leaves not set", () => {
    const draft = { ...uploadDraft(null), slots: "3" };
    const patch = written(groupPatch(values, form({ draft })));
    const { jazz } = groupsIn(patch);
    expect(jazz.color).toBe("teal");
    expect((jazz.upload as Upload).slots).toBe(3);
    expect((jazz.upload as Upload).speed_limit).toBeNull();
    expect(jazz.answers).toEqual({ description: "hi" });
    expect(patch.set["transfers.group_order"]).toBeUndefined();
  });

  it("names the shares an unticked group leaves seen by no one", () => {
    const patch = written(groupPatch(values, form({ seen: ["live"] })));
    expect(patch.set["shares.visible_to"]).toEqual({ Rare: [], live: ["buddies", "jazz"] });
    expect(patch.hidden).toEqual(["Rare"]);
  });

  it("lets the members of a renamed group go on sending us files", () => {
    const sent = {
      transfers: { ...values.transfers, download: { received: { from: ["jazz", "buddies"] } } }
    };
    const key = "transfers.download.received.from";
    expect(written(groupPatch(sent, form({ name: "swing" }))).set[key]).toEqual([
      "swing",
      "buddies"
    ]);
    expect(deletePatch(sent, "jazz").set[key]).toEqual(["buddies"]);
  });

  it("keeps a renamed group's rules, whoever they are for", () => {
    const rules = rulesDraft(values.transfers.groups.buddies);
    const patch = groupPatch(
      values,
      form({ from: "buddies", name: "pals", seen: ["live"], rules })
    );
    expect(groupsIn(patch).pals.buddies).toBe(true);
    expect(groupsIn(patch).buddies).toBeUndefined();
  });

  it("adds what changes in what members are told to what the group holds", () => {
    const answers = { free_slot: "no", picture: null };
    expect(groupsIn(groupPatch(values, form({ answers })))).toMatchObject({
      jazz: { answers: { description: "hi", free_slot: "no", picture: null } }
    });
  });

  it("writes everyone's group nothing but its upload settings", () => {
    const draft = { ...uploadDraft(null), slots: "3" };
    const patch = written(
      groupPatch(values, form({ from: "default", name: "default", seen: null, draft }))
    );
    expect(groupsIn(patch).default).toEqual({ color: "blue", upload: expect.anything() });
    expect((groupsIn(patch).default.upload as Upload).slots).toBe(3);
    expect(Object.keys(patch.set)).toEqual(["transfers.groups"]);
  });

  it("writes every rule of a group, or refuses one a person can fix", () => {
    const ruled = (fields: object) =>
      groupPatch(
        values,
        form({ from: "few", name: "few", seen: [], rules: { ...rulesDraft({}), ...fields } })
      );
    const all = {
      buddies: true,
      privileged: true,
      bounds: { files: "500", directories: "" },
      countries: "se, NO"
    };
    const { few } = groupsIn(ruled(all));
    expect(few).toMatchObject({
      buddies: true,
      privileged: true,
      shares_fewer_than: { files: 500, directories: null },
      countries: ["SE", "NO"]
    });
    // what was written opens as it was typed, and a rule taken off is off
    expect(rulesDraft(few)).toEqual({ ...all, countries: "SE, NO" });
    expect(groupsIn(ruled({})).few).toMatchObject({
      buddies: false,
      privileged: false,
      shares_fewer_than: { files: null, directories: null },
      countries: []
    });
    expect(ruled({ bounds: { files: "0", directories: "1" } })).toEqual({
      error: "Shares fewer files than must be at least 1"
    });
    expect(ruled({ countries: "Sweden" })).toHaveProperty("error");
  });
});

describe("who is in a group", () => {
  const fewer = (files: number | null, directories: number | null) =>
    whoIn(
      { rules: ["sharesFewerThan"], members: 9 },
      { shares_fewer_than: { files, directories } }
    );

  it("is said a phrase for each rule", () => {
    const rules: Schemas["GroupRule"][] = ["buddies", "privileged", "countries"];
    expect(whoIn({ rules, members: 9 }, { countries: ["SE", "NO"] })).toEqual([
      "Buddies",
      "Privileged users",
      "SE, NO"
    ]);
    expect(fewer(1, null)).toEqual(["Shares fewer than 1 file"]);
    expect(fewer(1001, 5)).toEqual(["Shares fewer than 1,001 files or 5 folders"]);
  });

  it("is the users put in it when it has no rule", () => {
    expect(whoIn({ rules: [], members: 3 }, {})).toEqual(["3 users added by hand"]);
  });
});

it("every group but everyone's can be named by an option", () => {
  const groups = { nordic: { countries: ["SE"] }, default: {}, jazz: {} };
  expect(groupChoices({ transfers: { groups } })).toEqual(["jazz", "nordic"]);
});

it("a user's limits all lifted by one group are said once", () => {
  const limits = (["queued", "daily", "weekly"] as const).flatMap((window) =>
    (["files", "megabytes", "failures"] as const).map((measure) => ({
      window,
      measure,
      limit: null,
      group: "vip"
    }))
  );
  const text = (held: typeof limits) =>
    uploadsText({
      queueGroup: "vip",
      slots: null,
      speedLimitGroup: "vip",
      speedLimit: null,
      limits: held
    });
  expect(text(limits)).toContain("No per-user limits (vip)");
  expect(text(limits.slice(1))).toContain("No queued size limit (vip)");
});

describe("deleting a group", () => {
  it("takes it out of the groups and the order, and keeps its shares listed for no one", () => {
    const values = {
      transfers: { group_order: ["buddies", "jazz", "few"], groups: { jazz: {}, buddies: {} } },
      shares: { visible_to: { Rare: ["jazz"], live: ["jazz", "buddies"] } }
    };
    expect(deletePatch(values, "jazz")).toEqual({
      set: {
        "transfers.groups": { buddies: {} },
        "transfers.group_order": ["buddies", "few"],
        "shares.visible_to": { Rare: [], live: ["buddies"] }
      },
      hidden: ["Rare"]
    });
  });
});
