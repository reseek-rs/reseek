<script lang="ts">
  import { area, line } from "d3-shape";

  import { chartCurve } from "#lib/dashboard/chart.js";
  import { SPARKLINE_WIDTH } from "#lib/transfers/grid/columns.js";

  // the last speeds a transfer reported, as a small still area without axes; nothing until there
  // are two. Two paths of its own, as every moving row has one
  let { points }: { points: number[] } = $props();

  const HEIGHT = 14;
  const x = (_: number, i: number) => (i / (points.length - 1)) * SPARKLINE_WIDTH;
  const shapes = $derived.by(() => {
    // a transfer that reported only zeros draws along the bottom
    const top = Math.max(...points) || 1;
    const y = (speed: number) => HEIGHT - (speed / top) * HEIGHT;
    return {
      area: area<number>().x(x).y0(HEIGHT).y1(y).curve(chartCurve)(points),
      line: line<number>().x(x).y(y).curve(chartCurve)(points)
    };
  });
</script>

{#if points.length >= 2}
  <svg class="shrink-0 overflow-visible" width={SPARKLINE_WIDTH} height={HEIGHT} aria-hidden="true">
    <path d={shapes.area} fill="var(--color-accent)" fill-opacity="0.2" />
    <path d={shapes.line} fill="none" stroke="var(--color-accent)" stroke-width="1.25" />
  </svg>
{/if}
