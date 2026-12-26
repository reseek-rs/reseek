<script lang="ts">
  import Field from "#lib/components/Field.svelte";
  import Card from "#lib/components/ui/Card.svelte";
  import Select from "#lib/components/ui/Select.svelte";
  import { settings } from "#lib/settings.svelte.js";
  import { serverZone, TIME_ZONE_LABELS, type TimeZoneChoice } from "#lib/timezone.js";

  const own = Intl.DateTimeFormat().resolvedOptions().timeZone;
  const server = $derived(serverZone());
  /** each choice with the zone it stands for. the server's is offered when the daemon names one */
  const options = $derived(
    (
      [
        ["browser", own],
        ["server", server],
        ["utc", null]
      ] as [TimeZoneChoice, string | null][]
    )
      .filter(([choice]) => choice !== "server" || server || settings.timeZone === "server")
      .map(([choice, zone]) => ({
        value: choice,
        label: zone ? `${TIME_ZONE_LABELS[choice]} (${zone})` : TIME_ZONE_LABELS[choice]
      }))
  );
</script>

<!-- how this browser shows things, kept in it -->
<Card title="Display" description="Kept in this browser">
  <!-- no form around it, so nothing to check: the label is the select's own -->
  <Field label="Time zone" class="max-w-xs">
    <Select aria-label="Time zone" bind:value={settings.timeZone} {options} />
  </Field>
</Card>
