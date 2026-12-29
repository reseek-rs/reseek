<script lang="ts" module>
  import { gridView } from "#lib/lists/table.svelte.js";

  /** the shares table's sort and column widths, kept in this browser */
  const sharesView = gridView(
    "reseek.system.shares",
    ["host", "path", "folders", "files", "alias", "remote", "visible"],
    null
  );
</script>

<script lang="ts">
  import CopyIcon from "@lucide/svelte/icons/copy";
  import FolderIcon from "@lucide/svelte/icons/folder";
  import RefreshCwIcon from "@lucide/svelte/icons/refresh-cw";
  import XIcon from "@lucide/svelte/icons/x";
  import { untrack } from "svelte";

  import { api, type Schemas } from "#lib/api/client.js";
  import { app } from "#lib/app.svelte.js";
  import LoadError from "#lib/components/LoadError.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import Card from "#lib/components/ui/Card.svelte";
  import Dialog from "#lib/components/ui/Dialog.svelte";
  import EmptyRow from "#lib/components/ui/EmptyRow.svelte";
  import * as Filter from "#lib/components/ui/filter/filter.js";
  import GridHeader from "#lib/components/ui/GridHeader.svelte";
  import MiddleTruncate from "#lib/components/ui/MiddleTruncate.svelte";
  import Notice from "#lib/components/ui/Notice.svelte";
  import Progress from "#lib/components/ui/Progress.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Spinner from "#lib/components/ui/Spinner.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import AudiencePicker from "#lib/components/users/groups/AudiencePicker.svelte";
  import { columnOf, fieldOf } from "#lib/config/sections.js";
  import { valueAt } from "#lib/config/values.js";
  import { adminView } from "#lib/config/view.svelte.js";
  import { editabilityOf, writeFromPage } from "#lib/config/write.js";
  import { Busy } from "#lib/feedback/busy.svelte.js";
  import { copyText } from "#lib/feedback/clipboard.svelte.js";
  import { toast } from "#lib/feedback/toast.svelte.js";
  import { columnWidth, formatCount, plural, WIDEST } from "#lib/format.js";
  import { freezesWhileUsed } from "#lib/lists/interaction.svelte.js";
  import { Keyed } from "#lib/lists/keyed.svelte.js";
  import { ListControl } from "#lib/lists/list.svelte.js";
  import { Grid, keptIn } from "#lib/lists/table.svelte.js";
  import { keepCurrent } from "#lib/live/keep.svelte.js";
  import { live } from "#lib/live/live.svelte.js";
  import { Loader } from "#lib/loader.svelte.js";
  import { href } from "#lib/nav.js";
  import { call } from "#lib/request.js";
  import { session } from "#lib/session.svelte.js";
  import { audienceText, contentsText } from "#lib/system/shares.js";
  import { kept } from "#lib/ui/kept.svelte.js";
  import { groupChoices, VISIBLE_TO, type VisibleTo, withAudience } from "#lib/users/groups.js";

  import AddShare from "./AddShare.svelte";

  // the shared directories by host, the exclusions, and the scan that counts them
  type Row = Schemas["Share"] & { host: string };

  const key = (r: Row) => `${r.host}\u0000${r.localPath}`;
  const rows = new Keyed<Row>(key);
  const shares = Loader.keyed(
    "shares",
    () => call(() => api.GET("/api/v0/shares")),
    (byHost) =>
      rows.reconcile(
        Object.entries(byHost).flatMap(([host, list]) => list.map((s) => ({ ...s, host })))
      )
  );
  keepCurrent(() => void shares.load(), undefined, rows.freeze);
  void shares.load();

  const scan = $derived(app.state?.shares);
  // a relay agent's shares come and go with it
  const hosts = $derived(scan?.hosts?.join("\u0000") ?? "");
  // each state frame is a new object, so the flags are read out on their own and the effect
  // below runs only when one of them changes
  const pending = $derived(scan?.scanPending);
  const scanning = $derived(scan?.scanning);
  // a scan that starts or ends changes the counts; they are written just after the state flips
  $effect(() => {
    void hosts;
    if (pending === undefined) return;
    untrack(() => void shares.load());
    if (scanning) return;
    const timer = setTimeout(() => void shares.load(), 1_000);
    return () => clearTimeout(timer);
  });

  const AUDIENCE = columnOf(VISIBLE_TO, "").label;
  const grid = new Grid<Row>({
    columns: () => [
      { id: "host", label: "Host", width: "6rem", value: (r) => r.host.toLowerCase() },
      {
        id: "path",
        label: "Local path",
        width: "12rem",
        grow: true,
        value: (r) => r.localPath.toLowerCase()
      },
      {
        id: "folders",
        label: "Folders",
        width: columnWidth(WIDEST.count),
        end: true,
        descFirst: true,
        value: (r) => r.directories ?? -1
      },
      {
        id: "files",
        label: "Files",
        width: columnWidth(WIDEST.count),
        end: true,
        descFirst: true,
        value: (r) => r.files ?? -1
      },
      {
        id: "alias",
        label: "Alias",
        width: "6rem",
        grow: true,
        value: (r) => r.alias.toLowerCase()
      },
      {
        id: "remote",
        label: "Remote path",
        width: "6rem",
        grow: true,
        value: (r) => r.remotePath.toLowerCase()
      },
      {
        id: "visible",
        label: AUDIENCE,
        width: "11.5rem",
        value: (r) => audienceText(r.visibleTo)
      }
    ],
    data: () => rows.rows.filter((r) => !r.isExcluded),
    ...keptIn(sharesView),
    ties: "path"
  });
  const shared = $derived(grid.rows);
  const excluded = $derived(rows.rows.filter((r) => r.isExcluded));
  const write = $derived(session.can("readWrite"));
  const busy = new Busy();
  let open = $state<Row | null>(null);
  const opened = kept(() => open);

  const sharedList = new ListControl<Row>({
    lines: () => shared,
    key,
    id: key,
    onopen: (r) => (open = r),
    typeahead: (r) => r.alias
  });
  const excludedList = new ListControl<Row>({ lines: () => excluded, key, id: key });

  let contents = $state<string | null>(null);
  let contentsError = $state("");
  // each share opened reads its contents
  $effect(() => {
    const share = open;
    if (!share) return;
    contents = null;
    contentsError = "";
    untrack(async () => {
      const outcome = await call(() =>
        api.GET("/api/v0/shares/{id}/contents", { params: { path: { id: share.id } } })
      );
      if (open !== share) return;
      if (outcome.ok) contents = contentsText(share, outcome.data);
      else contentsError = outcome.error;
    });
  });

  // who sees each share is an option, changed here when the options can be changed from a page
  const admin = $derived(session.can("administrator"));
  const view = adminView();
  $effect(() => live.on("application.options", () => void shares.load()));
  const visibleTo = $derived((valueAt(view.data?.values, VISIBLE_TO) ?? {}) as VisibleTo);
  const settable = $derived(
    !!view.data && admin && editabilityOf(view.data, [VISIBLE_TO]).mode !== "locked"
  );
  const choices = $derived(groupChoices(view.data?.values));
  /** a share's audience is being written, and the options read again after it */
  let showing = $state(false);
  const showTo = async (r: Row, groups: string[] | null) => {
    if (!view.data) return;
    showing = true;
    const outcome = await writeFromPage(view, {
      [VISIBLE_TO]: withAudience(visibleTo, r.alias, groups)
    });
    showing = false;
    if (!outcome.ok) return toast(outcome.error, "error");
    // every share on any host with the alias, as the daemon matches it
    for (const row of rows.rows)
      if (row.alias.toLowerCase() === r.alias.toLowerCase())
        rows.upsert({ ...row, visibleTo: groups });
  };
</script>

<div class="flex flex-wrap items-center gap-inline">
  {#if write && scan}
    {#if scan.scanning}
      <Button
        icon="start"
        variant="danger"
        disabled={busy.running}
        onclick={() => void busy.run(() => call(() => api.POST("/api/v0/shares/scan/cancel")))}>
        <XIcon />Cancel scan
      </Button>
    {:else}
      <Button
        icon="start"
        variant={scan.scanPending ? "secondary" : "primary"}
        class={scan.scanPending ? "text-warning-text" : undefined}
        disabled={busy.running}
        onclick={() =>
          void busy.run(() =>
            call(() => api.POST("/api/v0/shares/scan", { params: { query: {} } }))
          )
        }>
        {#if busy.running}<Spinner class="size-4" />{:else}<RefreshCwIcon />{/if}Rescan now
      </Button>
    {/if}
  {/if}
  <AddShare onadded={() => void shares.load()} />
</div>

{#if scan?.faulted}
  <Notice kind="warning">The last scan failed. See Logs for details.</Notice>
{:else if scan?.cancelled}
  <Notice kind="warning">The last scan was canceled. Shares may be incomplete.</Notice>
{/if}
<LoadError loader={shares} />

{#if scan?.scanning}
  {const percent = $derived(Math.round(scan.scanProgress * 100))}
  <div
    class="flex flex-col gap-2 rounded-card border bg-surface p-4"
    role="status"
    aria-live="polite">
    <div class="flex items-baseline gap-3">
      <span class="text-sm font-medium">Scanning shares</span>
      <span class="ml-auto text-sm font-medium tabular-nums">{percent}%</span>
    </div>
    <Progress value={percent} label="Scan progress" />
    <span class="text-xs text-fg-muted tabular-nums">
      Found {plural(scan.files, "file", "files")} in
      {plural(scan.directories, "folder", "folders")} so far
    </span>
  </div>
{/if}
{#if shares.loading && !rows.size}
  <Skeleton class="h-40" />
{:else}
  <Card title="Shares" class={scan?.scanning ? "opacity-60" : undefined}>
    {#snippet action()}
      <Filter.Bar filters={[]} total={shared.length} noun={["share", "shares"]} />
    {/snippet}
    {#snippet flush()}
      <div
        class="overflow-clip border-t text-sm outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-inset"
        role="grid"
        aria-label="Shared folders"
        aria-multiselectable="true"
        aria-activedescendant={sharedList.activeId}
        tabindex="0"
        {@attach sharedList.attach}
        {@attach freezesWhileUsed(rows.freeze)}>
        <GridHeader pinned {grid} class="h-8 border-b bg-surface-muted text-fg-muted" />
        <div role="rowgroup" class="overflow-x-auto">
          {#each shared as r, i (key(r))}
            <div
              role="row"
              {...sharedList.line(r, i)}
              class={["grid items-center list-row row-pad", r.derivedFrom && "text-fg-muted"]}
              style={grid.row}>
              <Tooltip text={r.host} clipped>
                {#snippet child({ props })}
                  <span {...props} role="gridcell" class="truncate px-2">{r.host}</span>
                {/snippet}
              </Tooltip>
              <span role="gridcell" class="min-w-0 px-2">
                <!-- shares often sit side by side in one folder, so a path is cut in the middle -->
                <Tooltip text={r.localPath} dense>
                  {#snippet child({ props })}
                    <button
                      {...props}
                      type="button"
                      class="flex max-w-full items-center gap-1.5 text-left font-mono text-xs text-accent hover:underline"
                      onclick={() => (open = r)}>
                      <FolderIcon class="size-4 shrink-0" />
                      <MiddleTruncate text={r.localPath} path />
                    </button>
                  {/snippet}
                </Tooltip>
                {#if r.derivedFrom}
                  <span class="text-xs">
                    Shared because
                    <a href={href("/system/settings")} class="underline">
                      {fieldOf("shares.share_downloads").label}
                    </a>
                    is on (<code>{r.derivedFrom}</code>)
                  </span>
                {/if}
              </span>
              {#each [r.directories, r.files] as count, at (at)}
                {const text = $derived(count == null ? "?" : formatCount(count))}
                <Tooltip {text} clipped>
                  {#snippet child({ props })}
                    <span {...props} role="gridcell" class="truncate px-2 text-right tabular-nums">
                      {text}
                    </span>
                  {/snippet}
                </Tooltip>
              {/each}
              <Tooltip text={r.alias} clipped>
                {#snippet child({ props })}
                  <span {...props} role="gridcell" class="truncate px-2">{r.alias}</span>
                {/snippet}
              </Tooltip>
              <Tooltip text={r.remotePath} dense>
                {#snippet child({ props })}
                  <span {...props} role="gridcell" class="flex min-w-0 px-2 font-mono text-xs">
                    <MiddleTruncate text={r.remotePath} path />
                  </span>
                {/snippet}
              </Tooltip>
              <span role="gridcell" class="px-2">
                {#if settable}
                  <AudiencePicker
                    value={r.visibleTo}
                    {choices}
                    label={`${AUDIENCE}, ${r.alias}`}
                    disabled={showing}
                    class="w-full"
                    onchange={(groups) => void showTo(r, groups)} />
                {:else}
                  <span class="truncate">{audienceText(r.visibleTo)}</span>
                {/if}
              </span>
            </div>
          {:else}
            <EmptyRow text="No shares" />
          {/each}
        </div>
      </div>
    {/snippet}
  </Card>

  <Card title="Excluded paths">
    {#snippet action()}
      <Filter.Bar filters={[]} total={excluded.length} noun={["path", "paths"]} />
    {/snippet}
    {#snippet flush()}
      <div
        class="border-t text-sm outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-inset"
        role="grid"
        aria-label="Excluded paths"
        aria-multiselectable="true"
        aria-activedescendant={excludedList.activeId}
        tabindex="0"
        {@attach excludedList.attach}>
        {#each excluded as r, i (key(r))}
          <div
            role="row"
            {...excludedList.line(r, i)}
            class="flex items-center gap-2 list-row px-4 row-pad">
            <XIcon class="size-4 shrink-0 text-danger" />
            <span role="gridcell" class="min-w-0 font-mono text-xs wrap-anywhere">
              {r.localPath}
            </span>
          </div>
        {:else}
          <EmptyRow text="No exclusions" />
        {/each}
      </div>
    {/snippet}
  </Card>
{/if}

<Dialog
  bind:open={() => open !== null, (o) => !o && (open = null)}
  title={opened.current?.localPath ?? ""}
  class="w-[min(56rem,calc(100vw-2rem))]">
  {#if contentsError}
    <Notice kind="error">{contentsError}</Notice>
  {:else if contents === null}
    <Skeleton class="h-64" />
  {:else}
    <pre
      class="max-h-[60svh] overflow-auto rounded-control bg-surface-muted p-3 font-mono text-xs"
      >{contents}</pre>
  {/if}
  {#snippet footer()}
    <Button
      icon="start"
      variant="outline"
      disabled={!contents}
      onclick={() => void copyText(contents ?? "")}>
      <CopyIcon />Copy
    </Button>
    <Button variant="ghost" onclick={() => (open = null)}>Close</Button>
  {/snippet}
</Dialog>
