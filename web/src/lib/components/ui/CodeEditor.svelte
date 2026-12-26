<script lang="ts">
  import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
  import { HighlightStyle, StreamLanguage, syntaxHighlighting } from "@codemirror/language";
  import { json } from "@codemirror/legacy-modes/mode/javascript";
  import { properties } from "@codemirror/legacy-modes/mode/properties";
  import { toml } from "@codemirror/legacy-modes/mode/toml";
  import { Compartment, EditorState } from "@codemirror/state";
  import { EditorView, keymap, lineNumbers } from "@codemirror/view";
  import { tags } from "@lezer/highlight";
  import { untrack } from "svelte";

  import { cn } from "#lib/ui/cn.js";

  const MODES = { toml, json, properties };

  type Props = {
    "value": string;
    /** what the text is highlighted as */
    "language": keyof typeof MODES;
    "readonly"?: boolean;
    /** called with the whole text after each edit */
    "onchange"?: (text: string) => void;
    "aria-label": string;
    "class"?: string;
  };

  let {
    value,
    language,
    readonly = false,
    onchange,
    "aria-label": label,
    "class": className
  }: Props = $props();

  let view: EditorView | null = null;
  /** holds what follows the props after the editor is made: the read-only state and the label */
  const access = new Compartment();
  const accessOf = (locked: boolean, name: string) => [
    EditorState.readOnly.of(locked),
    EditorView.editable.of(!locked),
    EditorView.contentAttributes.of({ "aria-label": name })
  ];

  // colors from the page's tokens, so the editor follows the light and dark themes
  const theme = EditorView.theme({
    "&": { backgroundColor: "var(--color-surface)", color: "var(--color-fg)", height: "100%" },
    ".cm-content": { fontFamily: "var(--font-mono)", caretColor: "var(--color-fg)" },
    ".cm-gutters": {
      backgroundColor: "var(--color-surface-muted)",
      color: "var(--color-fg-muted)",
      border: "none"
    },
    "&.cm-focused": { outline: "none" },
    ".cm-activeLine": { backgroundColor: "transparent" },
    ".cm-selectionBackground, &.cm-focused .cm-selectionBackground": {
      backgroundColor: "var(--color-accent-soft)"
    }
  });

  // a language only tags its tokens. this is what gives a tag its color
  const highlight = HighlightStyle.define([
    { tag: tags.comment, color: "var(--color-fg-muted)", fontStyle: "italic" },
    { tag: tags.string, color: "var(--color-success-text)" },
    { tag: [tags.number, tags.atom, tags.bool, tags.null], color: "var(--color-warning-text)" },
    { tag: [tags.propertyName, tags.definition(tags.variableName)], color: "var(--color-info)" },
    { tag: [tags.keyword, tags.heading], color: "var(--color-accent)" }
  ]);

  // made once: the attachment would make it again whenever a value it reads changed
  const mount = (node: HTMLElement) => {
    const editor = untrack(() => create(node));
    view = editor;
    return () => {
      editor.destroy();
      view = null;
    };
  };

  const create = (node: HTMLElement) =>
    new EditorView({
      parent: node,
      state: EditorState.create({
        doc: value,
        extensions: [
          lineNumbers(),
          history(),
          keymap.of([...defaultKeymap, ...historyKeymap]),
          StreamLanguage.define(MODES[language]),
          syntaxHighlighting(highlight),
          theme,
          access.of(accessOf(readonly, label)),
          EditorView.updateListener.of((update) => {
            if (update.docChanged) onchange?.(update.state.doc.toString());
          })
        ]
      })
    });

  $effect(() => {
    const extensions = accessOf(readonly, label);
    view?.dispatch({ effects: access.reconfigure(extensions) });
  });

  // a new value from outside replaces the text, unless it is the text already shown
  $effect(() => {
    const next = value;
    if (view && view.state.doc.toString() !== next) {
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: next } });
    }
  });
</script>

<div class={cn("overflow-auto rounded-control border text-sm", className)} {@attach mount}></div>
