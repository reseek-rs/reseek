<script lang="ts">
  import type { Schemas } from "#lib/api/client.js";
  import Username from "#lib/components/users/Username.svelte";

  type Props = {
    branch: Schemas["DistributedNetworkState"];
    /** our own name, absent before login */
    me?: string | null;
  };

  // our branch from its root down to our children. a parent sends only its root and level, so
  // the users between the root and our parent are counted, never named
  let { branch, me }: Props = $props();

  type Row =
    | { kind: "user"; name: string }
    | { kind: "unknown" }
    | { kind: "between"; count: number }
    | { kind: "me" };

  const above = $derived.by((): Row[] => {
    const parent = branch.parent;
    if (!parent) return [];
    const root = branch.branchRoot;
    if (root === parent) return [{ kind: "user", name: parent }];
    // our level is the parent's plus one, so levels 1 to level - 2 sit between root and parent
    const between = branch.branchLevel - 2;
    return [
      root ? { kind: "user", name: root } : { kind: "unknown" },
      ...(between > 0 ? [{ kind: "between", count: between } as const] : []),
      { kind: "user", name: parent }
    ];
  });

  const rows = $derived([...above, { kind: "me" } as const]);
  const note = $derived(
    [me && "you", branch.isBranchRoot ? "branch root" : !branch.parent && "no parent"].filter(
      Boolean
    )
  );
</script>

<ul class="tree text-sm">
  {#each rows as row, depth (depth)}
    <li class="node" class:chained={depth > 0} style:--depth={depth}>
      {#if row.kind === "user"}
        <Username name={row.name} />
      {:else if row.kind === "unknown"}
        <span class="text-fg-muted">Root unknown</span>
      {:else if row.kind === "between"}
        <span class="text-fg-muted">{row.count} more</span>
      {:else}
        {#if me}<Username name={me} />{:else}You{/if}
        {#if note.length}<span class="text-fg-muted">({note.join(", ")})</span>{/if}
      {/if}
    </li>
  {/each}
  {#each branch.children as child, i (child)}
    <li
      class="node chained"
      class:sibling={i < branch.children.length - 1}
      style:--depth={rows.length}>
      <Username name={child} />
    </li>
  {/each}
</ul>

<style>
  .tree {
    --indent: 1.25rem;
  }
  .node {
    position: relative;
    padding-block: 0.125rem;
    padding-left: calc(var(--depth) * var(--indent));
  }
  /* the elbow from the node above, ending at this name's middle */
  .chained::after {
    content: "";
    position: absolute;
    top: 0;
    left: calc((var(--depth) - 1) * var(--indent) + 0.375rem);
    width: 0.5rem;
    height: 0.875rem;
    border-left: 1px solid var(--color-border);
    border-bottom: 1px solid var(--color-border);
    border-bottom-left-radius: 0.25rem;
  }
  /* a child with siblings below keeps the line running down to them */
  .sibling::before {
    content: "";
    position: absolute;
    top: 0;
    bottom: 0;
    left: calc((var(--depth) - 1) * var(--indent) + 0.375rem);
    border-left: 1px solid var(--color-border);
  }
</style>
