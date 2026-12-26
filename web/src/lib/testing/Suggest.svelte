<script lang="ts">
  import * as Suggest from "#lib/components/ui/suggest/suggest.js";

  // a suggesting box with two entries, the first of them what Enter takes at rest, once
  // `settle` has answered when it is given. `lead` names the first entry, made anew when it changes
  type Props = {
    value: string;
    lead?: string;
    onchoose: (value: string) => void;
    settle?: () => Promise<unknown> | undefined;
  };
  let { value = $bindable(), lead = "one", onchoose, settle }: Props = $props();
</script>

<Suggest.Box bind:value first={lead} {settle} {onchoose} aria-label="Find">
  {#key lead}
    <Suggest.Item value={lead}>{lead === "one" ? "One" : lead}</Suggest.Item>
  {/key}
  <Suggest.Item value="two">Two</Suggest.Item>
</Suggest.Box>
