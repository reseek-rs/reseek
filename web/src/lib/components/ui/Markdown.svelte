<script lang="ts">
  import DOMPurify from "dompurify";
  import { marked } from "marked";

  import { cn } from "#lib/ui/cn.js";

  // text someone else wrote, as Markdown. what it renders to is cleaned before it is put on the
  // page, since Markdown may hold any HTML
  let { text, class: className }: { text: string; class?: string } = $props();

  const html = $derived.by(() => {
    // a template's content is never run or loaded, so the links can be changed in it
    const holder = document.createElement("template");
    holder.innerHTML = DOMPurify.sanitize(marked.parse(text, { async: false, gfm: true }));
    // a link leads away from the app, so it opens beside it
    for (const link of holder.content.querySelectorAll("a")) {
      link.target = "_blank";
      link.rel = "noreferrer";
    }
    return holder.innerHTML;
  });
</script>

<div class={cn("markdown text-sm", className)}>{@html html}</div>

<style>
  .markdown :global {
    :is(h1, h2, h3, h4) {
      margin: 0.75rem 0 0.25rem;
      font-weight: 600;
    }
    :is(h1, h2, h3, h4):first-child {
      margin-top: 0;
    }
    p,
    ul,
    ol,
    pre,
    blockquote {
      margin: 0.375rem 0;
    }
    ul,
    ol {
      padding-left: 1.25rem;
    }
    ul {
      list-style: disc;
    }
    ol {
      list-style: decimal;
    }
    a {
      color: var(--color-accent);
    }
    a:hover {
      text-decoration: underline;
    }
    code {
      border-radius: var(--radius-badge);
      background: var(--color-surface-muted);
      padding: 0 0.25rem;
      font-family: var(--font-mono);
      font-size: 0.8125rem;
    }
    pre {
      overflow-x: auto;
      border-radius: var(--radius-control);
      background: var(--color-surface-muted);
      padding: 0.5rem 0.75rem;
    }
    pre code {
      padding: 0;
    }
    blockquote {
      border-left: 2px solid var(--color-border);
      padding-left: 0.75rem;
      color: var(--color-fg-muted);
    }
    hr {
      margin: 0.75rem 0;
      border-color: var(--color-border);
    }
    img {
      max-width: 100%;
    }
  }
</style>
