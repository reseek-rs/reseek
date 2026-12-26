// Finds search boxes made outside the kit. A box that narrows a list is Filter.Text and one that
// looks something up is a suggest box, so `type="search"` belongs only to those and the input
// under them
import { posix } from "node:path";

import { parse } from "svelte/compiler";

/** the files that make search boxes, by their path from web/ */
const KIT = [
  "src/lib/components/ui/filter/Text.svelte",
  "src/lib/components/ui/Input.svelte",
  "src/lib/components/ui/suggest/"
];
const SUGGEST = "src/lib/components/ui/suggest/";
const INPUT = "src/lib/components/ui/Input.svelte";

/** where code sets an element's type, which may make a search box */
const SET_IN_CODE = /\.type\s*=(?!=)\s*|setAttribute\(\s*["'`]type["'`]\s*,\s*/gi;
/** a type written out as a string, ending the statement or call */
const WRITTEN_OUT = /^(["'`])([^"'`\\$]*)\1\s*(?:[;,)}\n]|$)/;

type Node = { type: string; start: number; [key: string]: unknown };
type Attribute = { type: string; start: number; name?: string; value?: unknown; expression?: Node };

/** The strings an attribute's value can be; `opaque` when some of it is not written out */
type Read = { values: string[]; opaque: boolean };

const NOTHING: Read = { values: [], opaque: false };
const OPAQUE: Read = { values: [], opaque: true };
const both = (a: Read, b: Read): Read => ({
  values: [...a.values, ...b.values],
  opaque: a.opaque || b.opaque
});

const readExpression = (node: Node): Read => {
  switch (node.type) {
    case "Literal":
      return typeof node.value === "string"
        ? { values: [node.value.toLowerCase()], opaque: false }
        : NOTHING;
    case "TemplateLiteral": {
      const quasis = node.quasis as { value: { cooked: string } }[];
      return (node.expressions as Node[]).length
        ? OPAQUE
        : { values: [quasis[0].value.cooked.toLowerCase()], opaque: false };
    }
    case "ConditionalExpression":
      return both(readExpression(node.consequent as Node), readExpression(node.alternate as Node));
    case "LogicalExpression":
      return both(readExpression(node.left as Node), readExpression(node.right as Node));
    case "Identifier":
      return node.name === "undefined" ? NOTHING : OPAQUE;
    default:
      return OPAQUE;
  }
};

/** What an attribute's value can be: `true` for one given no value, a text, or an expression */
const readValue = (value: unknown): Read => {
  if (value === true) return NOTHING;
  const parts = (Array.isArray(value) ? value : [value]) as Node[];
  if (parts.length === 1 && parts[0].type === "ExpressionTag") {
    return readExpression(parts[0].expression as Node);
  }
  if (parts.some((p) => p.type !== "Text")) return OPAQUE;
  return {
    values: [
      parts
        .map((p) => p.data as string)
        .join("")
        .toLowerCase()
    ],
    opaque: false
  };
};

/** What a spread can set `type` to: an object written out is read, anything else is opaque */
const readSpread = (expression: Node): Read => {
  if (expression.type !== "ObjectExpression") return OPAQUE;
  let read = NOTHING;
  for (const property of expression.properties as Node[]) {
    if (property.type !== "Property") return OPAQUE;
    const key = property.key as Node;
    const name = key.type === "Identifier" ? key.name : key.value;
    if (property.computed) return OPAQUE;
    if (name === "type") read = both(read, readExpression(property.value as Node));
  }
  return read;
};

/** The files each name the file's scripts import comes from, by their path from web/ */
const importsOf = (file: string, ast: ReturnType<typeof parse>) => {
  const sources = new Map<string, string>();
  for (const script of [ast.instance, ast.module]) {
    for (const statement of (script?.content.body ?? []) as Node[]) {
      if (statement.type !== "ImportDeclaration") continue;
      const source = (statement.source as { value: string }).value;
      const from = source.startsWith("#lib/")
        ? `src/lib/${source.slice("#lib/".length)}`
        : source.startsWith(".")
          ? posix.join(posix.dirname(file), source)
          : source;
      for (const specifier of statement.specifiers as { local: { name: string } }[]) {
        sources.set(specifier.local.name, from);
      }
    }
  }
  return sources;
};

const lineOf = (source: string, offset: number) => source.slice(0, offset).split("\n").length;

/**
 * Where `source`, the file at `file` (its path from web/), makes a search box outside the kit,
 * each as `file:line: what is wrong`
 */
export const searchBoxFaults = (file: string, source: string): string[] => {
  if (KIT.some((path) => file === path || (path.endsWith("/") && file.startsWith(path)))) {
    return [];
  }
  const faults: string[] = [];
  const fault = (offset: number, what: string) =>
    faults.push(`${file}:${lineOf(source, offset)}: ${what}`);
  for (const set of source.matchAll(SET_IN_CODE)) {
    const type = WRITTEN_OUT.exec(source.slice(set.index + set[0].length))?.[2].toLowerCase();
    if (type === undefined) {
      fault(set.index, "a type set in code that is not written out, so it may be a search box");
    } else if (type === "search") {
      fault(set.index, "a search box made in code: use Filter.Text, or a suggest box for a lookup");
    }
  }
  if (!file.endsWith(".svelte")) return faults;

  const ast = parse(source, { modern: true });
  const imports = importsOf(file, ast);
  const visit = (node: unknown) => {
    if (Array.isArray(node)) return node.forEach(visit);
    if (!node || typeof node !== "object") return;
    const element = node as Node;
    if (["RegularElement", "SvelteElement", "Component"].includes(element.type)) {
      check(element);
    }
    for (const [key, value] of Object.entries(element)) {
      if (key !== "attributes") visit(value);
    }
  };
  const check = (element: Node) => {
    const name = element.name as string;
    const from = imports.get(name.split(".")[0]) ?? "";
    const tag = element.type === "SvelteElement" ? readExpression(element.tag as Node) : null;
    const input =
      name === "input" ||
      from.startsWith(INPUT) ||
      (!!tag && (tag.opaque || tag.values.includes("input")));
    const suggest = element.type === "Component" && from.startsWith(SUGGEST);
    for (const attribute of element.attributes as Attribute[]) {
      const read =
        attribute.type === "SpreadAttribute"
          ? readSpread(attribute.expression!)
          : attribute.type === "Attribute" && attribute.name === "type"
            ? readValue(attribute.value)
            : NOTHING;
      if (read.values.includes("search") && !suggest) {
        fault(attribute.start, "a search box: use Filter.Text, or a suggest box for a lookup");
      } else if (read.opaque && input) {
        fault(attribute.start, "an input whose type is not written out, so it may be a search box");
      }
    }
  };
  visit(ast.fragment);
  return faults;
};
