<script lang="ts" module>
  import { fields, stored } from "#lib/stored.svelte.js";
  import type { SortBy } from "#lib/system/explorer.js";

  type Dir = "asc" | "desc";
  /** what a sort names to sort by, by name where it names nothing the explorer sorts by */
  const sortField = (by: unknown): SortBy => (by === "modified" ? "modified" : "name");

  /** the explorer's sort, kept in this browser as every list's view is */
  const sort = stored("reseek.system.files", (saved): { by: SortBy; dir: Dir } => {
    const { by, dir } = fields(saved);
    return { by: sortField(by), dir: dir === "desc" ? "desc" : "asc" };
  });
</script>

<script lang="ts">
  import { goto } from "$app/navigation";
  import EllipsisIcon from "@lucide/svelte/icons/ellipsis";
  import FileIcon from "@lucide/svelte/icons/file";
  import FileArchiveIcon from "@lucide/svelte/icons/file-archive";
  import FolderIcon from "@lucide/svelte/icons/folder";
  import FolderOpenIcon from "@lucide/svelte/icons/folder-open";
  import InfoIcon from "@lucide/svelte/icons/info";
  import RefreshCwIcon from "@lucide/svelte/icons/refresh-cw";
  import Trash2Icon from "@lucide/svelte/icons/trash-2";
  import { untrack } from "svelte";
  import { SvelteMap, SvelteSet } from "svelte/reactivity";

  import type { Target } from "#lib/analysis/analysis.js";
  import { analyzeBatch } from "#lib/analysis/batch.js";
  import { FILE_FILTERS, type MarkFilter, passes } from "#lib/analysis/marks.js";
  import { analyzable, analyzerOffered, marks } from "#lib/analysis/marks.svelte.js";
  import { api, type Schemas } from "#lib/api/client.js";
  import { app } from "#lib/app.svelte.js";
  import AnalysisMark from "#lib/components/analysis/AnalysisMark.svelte";
  import FileHeader from "#lib/components/files/FileHeader.svelte";
  import FileTree from "#lib/components/files/FileTree.svelte";
  import LocalFileItems from "#lib/components/files/LocalFileItems.svelte";
  import SelectionBar from "#lib/components/files/SelectionBar.svelte";
  import SortMenu from "#lib/components/files/SortMenu.svelte";
  import InspectorToggle from "#lib/components/inspector/InspectorToggle.svelte";
  import LocalFileInspector from "#lib/components/inspector/LocalFileInspector.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import Checkbox from "#lib/components/ui/Checkbox.svelte";
  import EmptyRow from "#lib/components/ui/EmptyRow.svelte";
  import * as Filter from "#lib/components/ui/filter/filter.js";
  import * as Menu from "#lib/components/ui/menu/menu.js";
  import Notice from "#lib/components/ui/Notice.svelte";
  import Select from "#lib/components/ui/Select.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Time from "#lib/components/ui/Time.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import { copyText } from "#lib/feedback/clipboard.svelte.js";
  import { confirmation } from "#lib/feedback/confirm.svelte.js";
  import { toast } from "#lib/feedback/toast.svelte.js";
  import { FILE_ACTIONS as A } from "#lib/files/actions.js";
  import type { FileColumn } from "#lib/files/columns.js";
  import { folderCaption } from "#lib/files/summary.js";
  import { dateTime, formatBytes, plural, saveUrl } from "#lib/format.js";
  import { inspector, useInspector } from "#lib/inspector/inspector.svelte.js";
  import { choiceField, ListAddress } from "#lib/lists/address.svelte.js";
  import type { ActiveFilter } from "#lib/lists/filtered.js";
  import { href } from "#lib/nav.js";
  import { call } from "#lib/request.js";
  import { session } from "#lib/session.svelte.js";
  import { type Entry, entries } from "#lib/system/explorer.js";
  import { archiveUrl, fileUrl, joinPath, type Root } from "#lib/system/localfiles.js";
  import { encodePath } from "#lib/transfers/content.js";
  import { Expansion } from "#lib/tree/expansion.svelte.js";
  import { type FolderNode, folderNode, type TreeLine, treeLines } from "#lib/tree/folders.js";
  import { TICK_REM } from "#lib/tree/indent.js";
  import { FILES } from "#lib/ui/bindings.js";
  import { isPressed } from "#lib/ui/keys.js";
  import { rem, viewport } from "#lib/ui/viewport.svelte.js";

  // the downloads or incomplete directory as a file explorer: browse, open, delete
  type Props = {
    root: Root;
    path: string;
    /** the address, which holds the root, the folder and the analysis filter */
    query: URLSearchParams;
    /** puts another address in its place */
    onquery: (query: URLSearchParams) => void;
  };
  let { root, path, query, onquery }: Props = $props();

  const parts = $derived(path.split("/").filter(Boolean));
  /** what each folder read so far holds, by its path under the root; the shown one is `path` */
  const listings = new SvelteMap<string, Schemas["FilesystemDirectory"]>();
  const expansion = new Expansion(false);
  const selected = new SvelteSet<string>();
  let tree = $state<ReturnType<typeof FileTree<Entry>> | null>(null);
  let error = $state("");
  let loading = $state(false);
  /** what the column headers and the Sort menu sort by */
  const SORTS: { id: SortBy; label: string }[] = [
    { id: "name", label: "Name" },
    { id: "modified", label: "Modified" }
  ];
  const listing = $derived(listings.get(path) ?? null);

  /**
   * Reads one folder; the one shown says when it can't be read, one below it toasts. A listing of
   * the root shown before is dropped
   */
  const read = async (at: string) => {
    const from = root;
    if (at === path) loading = true;
    const outcome = await call(() =>
      at
        ? api.GET("/api/v0/files/{root}/directories/{path}", {
            params: { path: { root: from, path: encodePath(at) }, query: {} }
          })
        : api.GET("/api/v0/files/{root}/directories", {
            params: { path: { root: from }, query: {} }
          })
    );
    if (from !== root) return;
    if (at === path) loading = false;
    if (outcome.ok) {
      listings.set(at, outcome.data);
      if (at === path) error = "";
    } else if (at === path) {
      error = outcome.status === 404 ? `/${root}/${path} does not exist` : outcome.error;
      listings.delete(at);
    } else {
      toast(outcome.error, "error");
      expansion.set(at, false);
    }
  };
  /** Reads the shown folder again with every open folder under it */
  const load = () => {
    for (const at of listings.keys()) {
      if (at !== path && !expansion.isOpen(at)) listings.delete(at);
    }
    void read(path);
    for (const at of listings.keys()) if (at !== path) void read(at);
  };
  $effect(() => {
    void root;
    void path;
    untrack(() => {
      selected.clear();
      listings.clear();
      expansion.reset(false);
      void read(path);
    });
  });

  const address = new ListAddress(
    {
      show: choiceField(
        "show",
        FILE_FILTERS.map((f) => f.id)
      )
    },
    () => query,
    (next) => onquery(next)
  );
  /** which files the list shows by their analysis, every file when null */
  const only = $derived<MarkFilter | null>(address.at.show || null);
  const shows = (e: Entry) =>
    e.kind !== "file" || !only || passes(only, marks.file(root, e.path), analyzable(e.name));
  const top = $derived(listing ? entries(listing, parts, sort.by, sort.dir) : []);
  /**
   * The tree's lines with the files `keep` lets through: the way up, the folders, open ones with
   * what they hold once read, then the shown folder's own files
   */
  const linesOf = (keep: (e: Entry) => boolean): TreeLine<Entry>[] => {
    const nodeOf = (folder: Entry): FolderNode<Entry> => {
      const read = listings.get(folder.path);
      const inside = read ? entries(read, folder.path.split("/"), sort.by, sort.dir) : [];
      const children = inside.filter((e) => e.kind === "directory").map(nodeOf);
      const items = inside.filter((e) => e.kind === "file" && keep(e));
      const at = { key: folder.path, path: folder.path, label: folder.name };
      return folderNode(at, items, children, (e) => e.size ?? 0);
    };
    const roots = top.filter((e) => e.kind === "directory").map(nodeOf);
    // the shown folder itself, which its own files and the way up belong to
    const here = folderNode(
      { key: path, path, label: parts.at(-1) ?? root },
      top.filter((e) => e.kind !== "directory" && keep(e)),
      roots,
      (e) => e.size ?? 0
    );
    return [
      ...top
        .filter((e) => e.kind === "up")
        .map((e) => ({ kind: "item" as const, key: e.key, item: e, depth: 0, folder: here })),
      ...treeLines(roots, expansion.isOpen, (e) => e.key),
      ...top
        .filter((e) => e.kind === "file" && keep(e))
        .map((e) => ({ kind: "item" as const, key: e.key, item: e, depth: 0, folder: here }))
    ];
  };
  const lines = $derived(linesOf(shows));
  const fileCount = (all: TreeLine<Entry>[]) =>
    all.filter((l) => l.kind === "item" && l.item.kind === "file").length;
  const shownFiles = $derived(fileCount(lines));
  /** the files the tree would show without the filter, which the shown ones are counted out of */
  const allFiles = $derived(only ? fileCount(linesOf(() => true)) : shownFiles);
  /** every entry read so far, by key, for the selection */
  const byKey = $derived.by(() => {
    const map = new Map<string, Entry>();
    for (const [at, read] of listings) {
      for (const e of entries(read, at.split("/").filter(Boolean), sort.by, sort.dir)) {
        map.set(e.key, e);
      }
    }
    return map;
  });
  const managed = $derived(app.option("remote_file_management") === true);
  $effect(() => marks.retain());
  const filters = $derived<ActiveFilter[]>(
    FILE_FILTERS.filter((f) => f.id === only).map((f) => ({
      id: f.id,
      label: f.label,
      clear: () => address.filter({ show: "" })
    }))
  );
  /** the key of the file the inspector shows, which follows focus in the tree */
  let shownKey = $state<string | null>(null);
  const shown = $derived.by(() => {
    const e = shownKey === null ? undefined : byKey.get(shownKey);
    // a file the filter takes out of the tree is not shown either
    return e && shows(e) ? e : undefined;
  });
  useInspector(
    inspected,
    () => !!shown,
    () => tree?.focus()
  );
  $effect(() => {
    void root;
    shownKey = null;
  });

  /** Queues every file under a folder whose extension the analyzer is offered for */
  const analyzeFolder = async (e: Entry) => {
    const listing = await call(() =>
      api.GET("/api/v0/files/{root}/directories/{path}", {
        params: { path: { root, path: encodePath(e.path) }, query: { recursive: true } }
      })
    );
    if (!listing.ok) return void toast(`Could not read ${e.name}: ${listing.error}`, "error");
    const candidates = (listing.data.files ?? []).map((f) => {
      const file = f.relativePath.replaceAll("\\", "/");
      const target: Target = { kind: "file", root, path: joinPath([e.path, file]) };
      return { target, name: file, finished: true };
    });
    await analyzeBatch(candidates, `${e.name} has no files to analyze`);
  };
  const write = $derived(session.can("readWrite"));
  const canDelete = $derived(managed && write);

  const go = (to: string[]) =>
    void goto(href(`/system/files?root=${root}&path=${encodeURIComponent(joinPath(to))}`));
  const open = async (e: Entry) => {
    if (e.kind === "up") return go(parts.slice(0, -1));
    if (e.kind === "directory") return go([...parts, e.name]);
    const tab = window.open("about:blank", "_blank");
    const url = await fileUrl(root, e.path, "inline");
    if (!url.ok) {
      tab?.close();
      return void toast(url.error, "error");
    }
    if (tab) tab.location.href = url.data;
  };
  const save = async (e: Entry) => {
    const url = await fileUrl(root, e.path, "attachment");
    if (url.ok) saveUrl(url.data);
    else toast(url.error, "error");
  };

  const remove = async (targets: Entry[]) => {
    const failed: string[] = [];
    for (const e of targets) {
      const encoded = encodePath(e.path);
      const outcome = await call(() =>
        e.kind === "directory"
          ? api.DELETE("/api/v0/files/{root}/directories/{path}", {
              params: { path: { root, path: encoded } }
            })
          : api.DELETE("/api/v0/files/{root}/files/{path}", {
              params: { path: { root, path: encoded } }
            })
      );
      if (!outcome.ok) {
        failed.push(
          `${e.name}: ${outcome.status === 403 ? "deleting files from the UI is turned off" : outcome.error}`
        );
      }
    }
    selected.clear();
    load();
    if (failed.length) toast(`Could not delete ${failed.join("; ")}`, "error");
    else
      toast(
        targets.length === 1
          ? `${targets[0].name} deleted`
          : `${plural(targets.length, "item", "items")} deleted`
      );
  };
  const askRemove = (targets: Entry[]) => {
    if (!targets.length || !canDelete) return;
    const one = targets[0];
    confirmation.ask(
      targets.length === 1
        ? {
            title: one.kind === "directory" ? "Delete folder?" : "Delete file?",
            body: `${one.path} will be deleted. This cannot be undone.`,
            confirm: "Delete",
            run: () => void remove(targets)
          }
        : {
            title: `Delete ${targets.length} items?`,
            body: "This cannot be undone",
            confirm: "Delete",
            run: () => void remove(targets)
          }
    );
  };

  /** the selected entries, never the way up */
  const chosen = $derived(
    [...selected].flatMap((key) => {
      const e = byKey.get(key);
      return e && e.kind !== "up" ? [e] : [];
    })
  );
  const dirEntry = (node: FolderNode<Entry>) => byKey.get(`d:${node.path}`);

  /** Delete removes the selection, or the row it is pressed on when nothing is selected */
  const onkey = (e: KeyboardEvent, line: TreeLine<Entry>) => {
    if (!isPressed(FILES.remove, e) || !canDelete) return false;
    const entry = line.kind === "item" ? line.item : dirEntry(line.node);
    if (!entry || (entry.kind === "up" && !chosen.length)) return false;
    askRemove(chosen.length ? chosen : [entry]);
    return true;
  };

  const sortTo = (by: string, dir: Dir) => {
    sort.by = sortField(by);
    sort.dir = dir;
  };
  /** the tree's width, which an open inspector narrows */
  let paneWidth = $state(0);
  // a phone leaves out the modified date and puts a file's size under its name, and a pane too
  // narrow for every column, as beside the inspector, leaves out the date, so a name keeps the
  // room it needs
  const layout = $derived(
    viewport.phone ? "phone" : paneWidth && paneWidth < 44 * rem.px ? "narrow" : "wide"
  );
  const columns = $derived<FileColumn[]>(
    layout === "phone"
      ? ["tick", "name", "menu"]
      : layout === "narrow"
        ? ["tick", "name", "size", "menu"]
        : ["tick", "name", "modified", "size", "menu"]
  );
  const COLUMNS = $derived(
    layout === "phone"
      ? `${TICK_REM}rem minmax(0,1fr) 2.5rem`
      : layout === "narrow"
        ? `${TICK_REM}rem minmax(0,1fr) 7rem 3rem`
        : `${TICK_REM}rem minmax(14rem,1fr) 10rem 7rem 3rem`
  );
  /** the tree shows no files and no folders, only the way up if anything */
  const empty = $derived(
    lines.every((l) => l.kind === "item" && l.item.kind === "up") && !allFiles
  );

  const FILES_NOUN = ["file", "files"] as const;

  /** past this many folders the path folds the ones between the first and the last two */
  const MAX_PARTS = 4;
  const steps = $derived(parts.map((part, i) => ({ part, to: parts.slice(0, i + 1) })));
  const folded = $derived(steps.length > MAX_PARTS ? steps.slice(1, -2) : []);
</script>

{#snippet inspected()}
  {#if shown}
    {const e = $derived(shown)}
    <LocalFileInspector
      entry={e}
      {root}
      onopen={() => void open(e)}
      onsave={() => void save(e)}
      ondelete={canDelete ? () => askRemove([e]) : undefined} />
  {/if}
{/snippet}

<nav aria-label="Location" class="flex gap-1">
  {#each
    [
      { id: "downloads", title: "Downloads" },
      { id: "incomplete", title: "Incomplete" }
    ] as t (t.id)
  }
    <a
      href={href(`/system/files?root=${t.id}`)}
      aria-current={root === t.id ? "page" : undefined}
      class="nav-tab">
      {t.title}
    </a>
  {/each}
</nav>

{#if !managed}
  <Notice kind="info">Turn on <code>remote_file_management</code> to delete files here</Notice>
{/if}

<div class="flex flex-wrap items-center gap-inline">
  <FolderOpenIcon class="size-4 text-fg-muted" />
  <nav aria-label="Path" class="flex min-w-0 flex-wrap items-center gap-0.5 font-mono text-sm">
    <a href={href(`/system/files?root=${root}`)} class="hover:underline">/{root}</a>
    {#each steps as step, i (`${i}/${step.part}`)}
      {#if !folded.includes(step)}
        <span class="text-fg-subtle">/</span>
        <a
          href={href(`/system/files?root=${root}&path=${encodeURIComponent(joinPath(step.to))}`)}
          class="min-w-0 wrap-anywhere hover:underline"
          dir="auto">
          {step.part}
        </a>
      {:else if step === folded[0]}
        <span class="text-fg-subtle">/</span>
        <Menu.Root>
          <Menu.Trigger>
            {#snippet child({ props })}
              <Button
                {...props}
                variant="ghost"
                size="icon-sm"
                class="size-6"
                aria-label={`${folded.length} more folders`}>
                <EllipsisIcon />
              </Button>
            {/snippet}
          </Menu.Trigger>
          <Menu.Content align="start" class="max-w-[min(32rem,calc(100vw-1rem))]">
            {#each folded as f (f.to.length)}
              <Menu.Item onSelect={() => go(f.to)}>
                <span class="truncate">{f.part}</span>
              </Menu.Item>
            {/each}
          </Menu.Content>
        </Menu.Root>
      {/if}
    {/each}
  </nav>
</div>

<Filter.Bar {filters} total={listing ? allFiles : null} noun={FILES_NOUN}>
  {#if analyzerOffered()}
    <Filter.Panel {filters}>
      <Select
        bind:value={() => only, (v) => address.filter({ show: v ?? "" })}
        aria-label="Show"
        class={["h-control-sm w-52 max-w-full", only && Filter.FILTERING]}
        options={[
          { value: null, label: "All files" },
          ...FILE_FILTERS.map((f) => ({ value: f.id, label: f.label }))
        ]} />
    </Filter.Panel>
  {/if}
  {#snippet view()}
    <SortMenu
      options={SORTS}
      sort={{ id: sort.by, dir: sort.dir }}
      onsort={(s) => sortTo(s.id, s.dir)} />
    <InspectorToggle />
  {/snippet}
  {#snippet actions()}
    <Button icon="start" variant="outline" size="sm" disabled={loading} onclick={load}>
      <RefreshCwIcon />Refresh
    </Button>
  {/snippet}
</Filter.Bar>

<!-- folders stay in view while the filter hides every file, so the tree has no empty state and
     the way back stays on this line -->
<Filter.Summary
  {filters}
  shown={shownFiles}
  total={allFiles}
  noun={FILES_NOUN}
  refocus={() => tree?.focus()}
  clearWhenEmpty />

<!-- what a line offers, from its ... button and from a right-click, a long press or the menu key -->
{#snippet entryItems(e: Entry)}
  {#if e.kind === "file"}
    <LocalFileItems
      onopen={() => void open(e)}
      analysis={
        analyzable(e.name) ? { target: { kind: "file", root, path: e.path }, name: e.name } : null
      }
      onsave={() => void save(e)}
      path={e.path} />
    <Menu.Item
      onSelect={() => {
        shownKey = e.key;
        inspector.show();
      }}>
      <InfoIcon />Details
    </Menu.Item>
  {:else}
    <Menu.Item onSelect={() => void open(e)}><FolderOpenIcon />Open</Menu.Item>
    <Menu.Item onSelect={() => saveUrl(archiveUrl(root, e.path))}>
      <FileArchiveIcon />Download as zip
    </Menu.Item>
    {#if write && analyzerOffered()}
      <Menu.Item onSelect={() => void analyzeFolder(e)}>
        <A.analyze.icon />{A.analyze.label}
      </Menu.Item>
    {/if}
    <Menu.Item onSelect={() => void copyText(e.path)}>
      <A.copyPath.icon />{A.copyPath.label}
    </Menu.Item>
  {/if}
  {#if canDelete}
    <Menu.Separator />
    <Menu.Item onSelect={() => askRemove([e])}><Trash2Icon />Delete</Menu.Item>
  {/if}
{/snippet}

{#snippet entryMenu(e: Entry)}
  <Menu.Root>
    <Menu.Trigger>
      {#snippet child({ props })}
        <Button {...props} variant="ghost" size="icon-sm" aria-label={`More for ${e.name}`}>
          <EllipsisIcon />
        </Button>
      {/snippet}
    </Menu.Trigger>
    <Menu.Content align="end">
      {@render entryItems(e)}
    </Menu.Content>
  </Menu.Root>
{/snippet}

{#snippet tick(e: Entry)}
  <Checkbox
    aria-label={`Select ${e.name}`}
    checked={selected.has(e.key)}
    onCheckedChange={(on) => (on ? selected.add(e.key) : selected.delete(e.key))} />
{/snippet}

{#snippet entryName(e: Entry)}
  <Tooltip text={e.path} dense>
    {#snippet child({ props })}<span {...props} class="truncate">{e.name}</span>{/snippet}
  </Tooltip>
{/snippet}

{#if error}
  <Notice kind="error">
    {error}
    {#snippet action()}
      <Button variant="ghost" size="sm" onclick={load}>Retry</Button>
    {/snippet}
  </Notice>
{:else if !listing}
  <div class="flex flex-col gap-px overflow-hidden rounded-card border bg-surface">
    {#each [0, 1, 2, 3, 4] as n (n)}
      <div class="flex h-9 items-center gap-3 px-3" aria-hidden="true">
        <Skeleton class="size-4" /><Skeleton class="h-3 flex-1" /><Skeleton class="h-3 w-28" />
      </div>
    {/each}
  </div>
{:else}
  <!-- an empty folder says so in a line, with no tree box -->
  {#if empty}
    <div class="rounded-card border bg-surface">
      <EmptyRow
        text={
          root === "downloads" && !path ? "No finished downloads yet" : "This folder is empty"
        } />
    </div>
  {:else}
    <div class="min-w-0" bind:clientWidth={paneWidth}>
      <FileTree
        bind:this={tree}
        class={[loading && "opacity-60"]}
        {lines}
        place={`files.${root}.${path}`}
        {expansion}
        label={`Files in /${root}/${path}`}
        columns={COLUMNS}
        {selected}
        idOf={(e) => e.key}
        tickable={(e) => e.kind !== "up"}
        menuable={(line) =>
          line.kind === "folder" ? !!dirEntry(line.node) : line.item.kind !== "up"
        }
        folderId={(node) => `d:${node.path}`}
        onopen={(e) => void open(e)}
        onopenfolder={(node) => go(node.path.split("/"))}
        {onkey}
        inspect={(e) => {
          if (e.kind === "file") shownKey = e.key;
        }}
        nameOf={(line) => (line.kind === "folder" ? line.node.label : line.item.name)}
        ontoggle={(opened, keys) => {
          // a folder's key is its path
          if (!opened) return;
          for (const at of keys) if (!listings.has(at)) void read(at);
        }}>
        {#snippet header(all)}
          <FileHeader
            {columns}
            {all}
            sortable={["name", "modified"]}
            sort={{ id: sort.by, dir: sort.dir }}
            onsort={(s) => sortTo(s.id, s.dir)} />
        {/snippet}
        {#snippet menu(line)}
          {const e = $derived(line.kind === "folder" ? dirEntry(line.node) : line.item)}
          {#if e}{@render entryItems(e)}{/if}
        {/snippet}
        {#snippet folder(node)}
          {const e = $derived(dirEntry(node))}
          {#if e}{@render tick(e)}{/if}
          <FolderIcon class="size-4 shrink-0 text-fg-muted" />
          <Tooltip text={node.path} dense>
            {#snippet child({ props })}
              <button
                {...props}
                type="button"
                class="min-w-0 truncate text-left hover:underline"
                onclick={() => go(node.path.split("/"))}>
                {node.label}
              </button>
            {/snippet}
          </Tooltip>
          {#if listings.has(node.path)}
            <span class="shrink-0 text-xs text-fg-muted tabular-nums">{folderCaption(node)}</span>
          {/if}
          {#if layout === "wide"}
            <span class="ml-auto w-40 shrink-0 text-xs text-fg-muted">
              {#if e?.modifiedAt}<Time at={e.modifiedAt} as="dateTime" />{/if}
            </span>
          {/if}
          {#if layout !== "phone"}
            <span class={["w-28 shrink-0", layout === "narrow" && "ml-auto"]}></span>
          {/if}
          <!-- the width that leaves the columns above under the file lines' columns -->
          {#if e}
            <span class={["flex w-8 justify-end row-action", layout === "phone" && "ml-auto"]}>
              {@render entryMenu(e)}
            </span>
          {/if}
        {/snippet}
        {#snippet item(e)}
          <span role="gridcell" class="flex">
            {#if e.kind !== "up"}{@render tick(e)}{/if}
          </span>
          <span role="gridcell" class="flex min-w-0 items-center gap-1.5">
            {#if e.kind === "file"}
              <FileIcon class="size-4 shrink-0 text-fg-muted" />
              {#if layout === "phone"}
                <span class="flex min-w-0 flex-col py-1">
                  {@render entryName(e)}
                  <span class="text-xs whitespace-nowrap text-fg-muted tabular-nums">
                    {e.size == null ? "" : formatBytes(e.size)}
                  </span>
                </span>
              {:else}
                {@render entryName(e)}
              {/if}
              <AnalysisMark mark={marks.file(root, e.path)} />
            {:else}
              <FolderIcon class="size-4 shrink-0 text-fg-muted" />
              <button
                type="button"
                class="truncate text-left hover:underline"
                onclick={() => void open(e)}>
                {e.name}
              </button>
            {/if}
          </span>
          {#if layout === "wide"}
            <span role="gridcell" class="text-xs text-fg-muted">
              {#if e.modifiedAt}<Time at={e.modifiedAt} as="dateTime" />{/if}
            </span>
          {/if}
          {#if layout !== "phone"}
            <span role="gridcell" class="pr-3 text-right tabular-nums">
              {e.size == null ? "" : formatBytes(e.size)}
            </span>
          {/if}
          <span role="gridcell" class="flex justify-end pr-1">
            {#if e.kind !== "up"}{@render entryMenu(e)}{/if}
          </span>
        {/snippet}
      </FileTree>
    </div>
  {/if}
  {#if chosen.length}
    <SelectionBar files={chosen} noun={["item", "items"]} onclear={() => selected.clear()}>
      {#snippet actions()}
        {#if canDelete}
          <Button icon="start" variant="danger" size="sm" onclick={() => askRemove(chosen)}>
            <Trash2Icon />Delete
          </Button>
        {/if}
      {/snippet}
    </SelectionBar>
  {/if}
{/if}
