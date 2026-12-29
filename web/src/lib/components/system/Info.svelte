<script lang="ts">
  import CheckIcon from "@lucide/svelte/icons/check";
  import ClipboardListIcon from "@lucide/svelte/icons/clipboard-list";
  import CopyIcon from "@lucide/svelte/icons/copy";
  import PowerIcon from "@lucide/svelte/icons/power";
  import RefreshCwIcon from "@lucide/svelte/icons/refresh-cw";
  import RotateCwIcon from "@lucide/svelte/icons/rotate-cw";
  import StarIcon from "@lucide/svelte/icons/star";
  import UnplugIcon from "@lucide/svelte/icons/unplug";

  import { api } from "#lib/api/client.js";
  import { app } from "#lib/app.svelte.js";
  import ErrorText from "#lib/components/settings/ErrorText.svelte";
  import Button from "#lib/components/ui/Button.svelte";
  import Card from "#lib/components/ui/Card.svelte";
  import Code from "#lib/components/ui/Code.svelte";
  import Skeleton from "#lib/components/ui/Skeleton.svelte";
  import Time from "#lib/components/ui/Time.svelte";
  import Tooltip from "#lib/components/ui/Tooltip.svelte";
  import Username from "#lib/components/users/Username.svelte";
  import { Busy } from "#lib/feedback/busy.svelte.js";
  import { CopyButton, copyText } from "#lib/feedback/clipboard.svelte.js";
  import { confirmation } from "#lib/feedback/confirm.svelte.js";
  import { toast } from "#lib/feedback/toast.svelte.js";
  import { formatBytes, formatCount, formatDuration, formatSpeed, plural } from "#lib/format.js";
  import { href } from "#lib/nav.js";
  import { serverStateText } from "#lib/reachability.js";
  import { call } from "#lib/request.js";
  import { session } from "#lib/session.svelte.js";
  import { REPOSITORY } from "#lib/shell/project.js";
  import { diagnostics, latestProblems } from "#lib/system/diagnostics.js";
  import { clock } from "#lib/ui/clock.svelte.js";
  import { RESTART } from "#lib/wording.js";

  import BranchTree from "./BranchTree.svelte";
  import InfoList from "./InfoList.svelte";
  import Uptime from "./Uptime.svelte";

  // the daemon's state at a glance, its whole state document, and the process controls
  const s = $derived(app.state);
  const write = $derived(session.can("readWrite"));
  const control = $derived(session.can("administrator") && session.canSignOut);
  const busy = new Busy();
  const admin = $derived(session.can("administrator"));

  // the agent's socket closes and its shares go; it connects again unless its configuration went
  const disconnectAgent = (name: string) =>
    busy.run(() =>
      call(() => api.DELETE("/api/v0/relay/agents/{name}", { params: { path: { name } } }))
    );

  const checkVersion = () =>
    busy.run(async () => {
      const outcome = await call(() =>
        api.GET("/api/v0/application/version/latest", { params: { query: { refresh: true } } })
      );
      if (outcome.ok) {
        const v = outcome.data;
        toast(
          v.isUpdateAvailable && v.latest
            ? `Version ${v.latest} is available`
            : `Version ${v.current} is the latest`
        );
      }
      return outcome;
    });

  const reconnect = () =>
    confirmation.ask({
      title: "Reconnect?",
      body: "Transfers in progress will be interrupted",
      confirm: "Reconnect",
      run: () =>
        void busy.run(async () => {
          const off = await call(() =>
            api.POST("/api/v0/server/disconnect", {
              body: { reason: "reconnecting from the web UI" }
            })
          );
          return off.ok ? call(() => api.POST("/api/v0/server/connect")) : off;
        })
    });
  const restart = () =>
    confirmation.ask({
      ...RESTART,
      run: () => void busy.run(() => call(() => api.POST("/api/v0/application/restart")))
    });
  const shutDown = () =>
    confirmation.ask({
      title: "Shut down reseek?",
      body: "It will have to be started again by hand",
      confirm: "Shut down",
      run: () => void busy.run(() => call(() => api.POST("/api/v0/application/shutdown")))
    });

  const dump = $derived(s ? JSON.stringify(s, null, 2) : "");

  const copying = new CopyButton();
  /** Copies what a bug report needs; an administrator's also carries the latest log problems */
  const copyDiagnostics = async () => {
    if (!s) return;
    const log = session.can("administrator")
      ? await call(() => api.GET("/api/v0/logs/live"))
      : null;
    const problems = log?.ok ? latestProblems(log.data) : [];
    await copying.copy(diagnostics(s, navigator.userAgent, problems));
  };
</script>

<div class="flex flex-wrap items-center gap-inline">
  {#if write}
    <Button
      icon="start"
      variant="outline"
      disabled={busy.running || !s}
      onclick={() => void checkVersion()}>
      <RefreshCwIcon />Check for updates
    </Button>
  {/if}
  {#if s?.user.username}
    <Button
      icon="start"
      variant="outline"
      href={`https://www.slsknet.org/qtlogin.php?username=${encodeURIComponent(s.user.username)}`}
      target="_blank"
      rel="noopener">
      <StarIcon class="text-warning-icon" />Get privileges
    </Button>
  {/if}
  <Button icon="start" variant="outline" disabled={!s} onclick={() => void copyDiagnostics()}>
    {#if copying.copied}<CheckIcon />Copied{:else}<ClipboardListIcon />Copy diagnostics{/if}
  </Button>
  <div class="ml-auto flex flex-wrap gap-inline">
    {#if write}
      <Button
        icon="start"
        variant={s?.pendingReconnect ? "secondary" : "outline"}
        class={s?.pendingReconnect ? "text-warning-text" : undefined}
        disabled={busy.running || !s}
        onclick={reconnect}>
        <UnplugIcon />Reconnect
      </Button>
    {/if}
    {#if control}
      <Button
        icon="start"
        variant="outline"
        class={s?.pendingRestart ? "text-warning-text" : undefined}
        disabled={busy.running || !s}
        onclick={restart}>
        <RotateCwIcon />Restart
      </Button>
      <Button icon="start" variant="danger" disabled={busy.running || !s} onclick={shutDown}>
        <PowerIcon />Shut down
      </Button>
    {/if}
  </div>
</div>

{#if !s}
  <Skeleton class="h-64" />
{:else}
  <div class="grid grid-cols-[minmax(0,1fr)] gap-section md:grid-cols-2 xl:grid-cols-3">
    <Card title="Version">
      <InfoList>
        <dt>Running</dt>
        <dd class="font-mono">{s.version.full}</dd>
        <dt>Latest</dt>
        <dd>
          {s.version.latest ?? "Not checked"}
          {#if s.version.isUpdateAvailable}
            <span class="text-warning-text">(update available)</span>
          {/if}
        </dd>
        <dt>Source</dt>
        <dd>
          <a href={REPOSITORY} target="_blank" rel="noreferrer" class="text-accent hover:underline">
            {REPOSITORY}
          </a>
        </dd>
        <dt>License</dt>
        <dd>
          AGPL-3.0-only,
          <a href={href("/system/info/licenses")} class="text-accent hover:underline">
            third-party licenses
          </a>
        </dd>
        {#if s.pendingRestart || s.pendingReconnect}
          <dt>Pending</dt>
          <dd class="text-warning-text">
            {s.pendingRestart && s.pendingReconnect
              ? "Restart and reconnect"
              : s.pendingRestart
                ? "Restart"
                : "Reconnect"}
          </dd>
        {/if}
        {#if s.configuration.lastReloadAt}
          <dt>Configuration loaded</dt>
          <dd><Time at={s.configuration.lastReloadAt} /></dd>
        {/if}
        {#if s.configuration.lastReloadError}
          <dt>Last reload error</dt>
          <dd class="text-danger"><ErrorText text={s.configuration.lastReloadError} /></dd>
        {/if}
      </InfoList>
    </Card>
    <Card title="Process">
      <InfoList>
        <dt>Running for</dt>
        <dd><Uptime since={s.startedAt} /></dd>
        <dt>Process ID</dt>
        <dd>{s.process.pid}</dd>
        <dt>Platform</dt>
        <dd>{s.process.os} ({s.process.arch})</dd>
        <dt>Memory</dt>
        <dd>{s.process.memoryBytes ? formatBytes(s.process.memoryBytes) : "Unknown"}</dd>
        <dt>Web addresses</dt>
        <dd class="font-mono">
          {#each s.listeners as url (url)}<span class="block">{url}</span>{:else}None{/each}
        </dd>
      </InfoList>
    </Card>
    <Card title="Soulseek">
      <InfoList>
        <dt>State</dt>
        <dd>{serverStateText(s.server)}</dd>
        <dt>Server</dt>
        <dd class="font-mono">
          {s.server.address ?? "?"}
          {s.server.ipEndPoint ? `(${s.server.ipEndPoint})` : ""}
        </dd>
        <dt>Account</dt>
        <dd>
          {#if s.user.username}<Username name={s.user.username} />{:else}?{/if}
        </dd>
        <dt>Privileges</dt>
        <dd>
          {#if !s.user.privileges.isPrivileged}
            None
          {:else if s.user.privileges.privilegedUntil}
            Until <Time at={s.user.privileges.privilegedUntil} as="full" />
          {:else}
            Until {formatDuration(s.user.privileges.privilegesRemaining)}
          {/if}
        </dd>
        <dt>Auto-reconnect</dt>
        <dd>
          {s.connectionWatchdog.isEnabled ? "On" : "Off"}
          {#if s.connectionWatchdog.nextAttemptAt}
            , next <Time at={s.connectionWatchdog.nextAttemptAt} />
          {/if}
        </dd>
      </InfoList>
    </Card>
    <Card title="Sharing">
      <InfoList>
        <dt>Shares</dt>
        <dd>
          {plural(s.shares.files, "file", "files")} in
          {plural(s.shares.directories, "folder", "folders")}
        </dd>
        <dt>Seen by others</dt>
        <dd>
          {plural(s.user.statistics.fileCount, "file", "files")},
          {formatSpeed(s.user.statistics.averageSpeed)},
          {plural(s.user.statistics.uploadCount, "upload", "uploads")}
        </dd>
        <dt>Incoming searches</dt>
        <dd>
          {formatCount(s.health.search.incoming.queueDepth)} queued,
          {formatCount(Math.round(s.health.search.incoming.latency))} ms response time,
          {formatCount(s.health.search.incoming.dropRate)} dropped this minute
        </dd>
      </InfoList>
    </Card>
    <Card title="Distributed network">
      <InfoList>
        <dt>Level</dt>
        <dd>{s.distributedNetwork.branchLevel}</dd>
        <dt>Children</dt>
        <dd>
          {formatCount(s.distributedNetwork.children.length)} of
          {formatCount(s.distributedNetwork.childLimit)},
          {s.distributedNetwork.canAcceptChildren ? "accepting more" : "not accepting more"}
        </dd>
      </InfoList>
      <BranchTree branch={s.distributedNetwork} me={s.user.username} />
    </Card>
    <Card title="Relay">
      <InfoList>
        <dt>Mode</dt>
        <dd>{s.relay.enabled ? "Controller" : "Off"}</dd>
        {#if s.relay.enabled}
          <dt>Agents</dt>
          <dd class="flex flex-col gap-3">
            {#each s.relay.agents as agent (agent.name)}
              <div class="flex items-start justify-between gap-inline">
                <div class="flex min-w-0 flex-col">
                  <Tooltip
                    text={`${agent.ipAddress}, version ${agent.version}${agent.device ? `, device ${agent.device}` : ""}`}>
                    {#snippet child({ props })}
                      <span {...props} class="w-fit">
                        {agent.name}
                      </span>
                    {/snippet}
                  </Tooltip>
                  <span class="text-fg-muted">
                    {agent.ipAddress}, connected <Time at={agent.connectedAt} />,
                    {#if !agent.ready}
                      sending shares
                    {:else if agent.sharesUpdatedAt}
                      shares from <Time at={agent.sharesUpdatedAt} />
                    {:else}
                      shares from ?
                    {/if}
                  </span>
                </div>
                {#if admin}
                  <Button
                    variant="outline"
                    size="sm"
                    class="shrink-0"
                    disabled={busy.running}
                    onclick={() => void disconnectAgent(agent.name)}>
                    Disconnect
                  </Button>
                {/if}
              </div>
            {:else}
              None connected
            {/each}
          </dd>
        {/if}
      </InfoList>
    </Card>
  </div>

  <Card title="State">
    {#snippet action()}
      <Button icon="start" variant="ghost" size="sm" onclick={() => void copyText(dump)}>
        <CopyIcon />Copy
      </Button>
    {/snippet}
    <Code class="max-h-[50svh] text-xs" language="json" aria-label="State" value={dump} readonly />
  </Card>
{/if}
