/**
 * The demo: a Vite plugin that answers every `/api` request of the dev server itself, from the
 * fixtures beside it, so the whole UI can be walked with no daemon running. `vite dev --mode demo`
 * turns it on, and `vite preview --mode demo` for the built UI; a build never includes it
 */

import { readFileSync } from "node:fs";
import type { IncomingMessage, ServerResponse } from "node:http";
import { join } from "node:path";

import type { Logger, Plugin, PreviewServer, ViteDevServer } from "vite";

import { follow } from "./live.ts";
import type { Bytes, Route } from "./router.ts";
import { routes } from "./routes.ts";

/** A schema of the OpenAPI document, as far as the plugin reads it */
type Schema = { $ref?: string; allOf?: Schema[]; required?: string[] };

/** What the plugin reads of the API's OpenAPI document */
type Document = {
  paths: Record<
    string,
    Record<
      string,
      {
        requestBody?: { required?: boolean; content: Record<string, { schema: Schema }> };
        responses: Record<string, { content?: object }>;
      }
    >
  >;
  components: { schemas: Record<string, Schema> };
};

/** One documented path, its segments `null` where a parameter goes */
type Template = { path: string; segments: (string | null)[]; names: string[] };

const compile = (path: string): Template => {
  const parts = path.split("/");
  return {
    path,
    segments: parts.map((part) => (part.startsWith("{") ? null : part)),
    names: parts.filter((part) => part.startsWith("{")).map((part) => part.slice(1, -1))
  };
};

/** A path whose segments are fixed where another's are parameters wins, as the daemon routes */
const specific = (a: Template, b: Template) => {
  for (let i = 0; i < Math.min(a.segments.length, b.segments.length); i++) {
    const fixedA = a.segments[i] !== null;
    const fixedB = b.segments[i] !== null;
    if (fixedA !== fixedB) return fixedA ? -1 : 1;
  }
  return 0;
};

/** Whether every segment of `pathname` decodes, as one with a broken escape can't be routed */
const decodes = (pathname: string) => {
  try {
    for (const part of pathname.split("/")) decodeURIComponent(part);
    return true;
  } catch (e) {
    if (e instanceof URIError) return false;
    throw e;
  }
};

/** The documented path `pathname` is, with its parameters, or null; it must decode */
const resolve = (templates: Template[], pathname: string) => {
  const parts = pathname.split("/");
  for (const template of templates) {
    if (template.segments.length !== parts.length) continue;
    const values: string[] = [];
    const fits = template.segments.every((segment, i) => {
      if (segment === null) values.push(decodeURIComponent(parts[i]));
      return segment === null || segment === parts[i];
    });
    if (fits) {
      return {
        template,
        params: Object.fromEntries(template.names.map((name, i) => [name, values[i]]))
      };
    }
  }
  return null;
};

const readBody = async (request: IncomingMessage): Promise<unknown> => {
  const chunks: Buffer[] = [];
  for await (const chunk of request) chunks.push(chunk as Buffer);
  const text = Buffer.concat(chunks).toString("utf8");
  if (!text || !request.headers["content-type"]?.includes("json")) return undefined;
  try {
    return JSON.parse(text);
  } catch {
    // a body that isn't JSON reaches the fixture as nothing, as no fixture reads one
    return undefined;
  }
};

/** Bytes, or the part a `Range` header asks for, as an `<audio>` element seeks with */
const sendBytes = (request: IncomingMessage, response: ServerResponse, bytes: Bytes) => {
  const total = bytes.body.length;
  const range = /^bytes=(\d*)-(\d*)$/.exec(request.headers.range ?? "");
  response.setHeader("Content-Type", bytes.type);
  response.setHeader("Accept-Ranges", "bytes");
  if (!range) {
    response.setHeader("Content-Length", total);
    response.end(bytes.body);
    return;
  }
  const start = range[1] ? Number(range[1]) : Math.max(0, total - Number(range[2]));
  const end = range[1] && range[2] ? Math.min(Number(range[2]), total - 1) : total - 1;
  response.statusCode = 206;
  response.setHeader("Content-Range", `bytes ${start}-${end}/${total}`);
  response.setHeader("Content-Length", end - start + 1);
  response.end(bytes.body.subarray(start, end + 1));
};

const sendJson = (response: ServerResponse, status: number, body: unknown) => {
  response.statusCode = status;
  response.setHeader("Content-Type", "application/json");
  response.end(JSON.stringify(body));
};

/** The fields a schema requires, through its references and the parts it is made of */
const required = (document: Document, schema: Schema): string[] => {
  const named = schema.$ref
    ? document.components.schemas[schema.$ref.split("/").at(-1) ?? ""]
    : null;
  return [
    ...(schema.required ?? []),
    ...(named ? required(document, named) : []),
    ...(schema.allOf ?? []).flatMap((part) => required(document, part))
  ];
};

/**
 * Why a body is not one the route takes, or null when it is: absent where one is required, or
 * missing a field its schema requires. The daemon refuses those before its handler runs, so the
 * fixtures never see them
 */
const refused = (document: Document, path: string, method: string, body: unknown) => {
  const asks = document.paths[path]?.[method.toLowerCase()]?.requestBody;
  const schema = asks?.content["application/json"]?.schema;
  if (!asks || !schema) return null;
  if (body === undefined) return asks.required ? "a JSON body is required" : null;
  if (typeof body !== "object" || body === null || Array.isArray(body)) {
    return required(document, schema).length ? "the body must be a JSON object" : null;
  }
  const missing = required(document, schema).filter((field) => !(field in body));
  return missing.length ? `missing field \`${missing[0]}\`` : null;
};

/** The first success the route documents: its status and whether it carries a body */
const success = (document: Document, path: string, method: string) => {
  const responses = document.paths[path]?.[method.toLowerCase()]?.responses ?? {};
  const status = Object.keys(responses).find((s) => s.startsWith("2"));
  if (status === undefined) return null;
  return {
    status: Number(status),
    empty: Object.keys(responses[status].content ?? {}).length === 0
  };
};

const handler = (root: string, logger: Logger) => {
  const document = JSON.parse(readFileSync(join(root, "../api/openapi.json"), "utf8")) as Document;
  const templates = Object.keys(document.paths).map(compile).sort(specific);
  const answered = new Map<string, Route>(routes.map((r) => [`${r.method} ${r.path}`, r]));

  /** Answers 400 for a request the daemon would refuse, with the line that names it */
  const refuse = (response: ServerResponse, request: string, why: string) => {
    logger.warn(`demo: refused ${request}: ${why}`, { timestamp: true });
    return sendJson(response, 400, {
      error: "The request is not one this call takes",
      detail: why
    });
  };

  return async (request: IncomingMessage, response: ServerResponse) => {
    const url = new URL(request.url ?? "/", "http://demo");
    const method = request.method ?? "GET";
    const named = `${method} ${url.pathname}`;
    if (!decodes(url.pathname)) return refuse(response, named, "the path has a broken escape");
    const found = resolve(templates, url.pathname);
    if (found?.template.path === "/api/v0/live") return follow(url, request, response);
    const route = found && answered.get(`${method} ${found.template.path}`);
    const documented = found && success(document, found.template.path, method);
    if (!found || !documented || (!route && (method === "GET" || !documented.empty))) {
      logger.warn(`demo: no fixture for ${named}`, { timestamp: true });
      return sendJson(response, 404, { error: "not_found", detail: "the demo has no fixture" });
    }
    const body = await readBody(request);
    const why = refused(document, found.template.path, method, body);
    if (why) return refuse(response, named, why);
    // a write the demo has no answer for changes nothing
    if (!route) {
      response.statusCode = documented.status;
      return response.end();
    }
    const asked = { path: found.params, query: url.searchParams, body } as never;
    for (const [name, value] of Object.entries(route.headers?.(asked) ?? {})) {
      response.setHeader(name, value);
    }
    if (route.kind === "empty") {
      route.answer(asked);
      response.statusCode = documented.status;
      return response.end();
    }
    if (route.kind === "bytes") return sendBytes(request, response, route.answer(asked));
    return sendJson(response, documented.status, route.answer(asked));
  };
};

/** Answers the API from the fixtures, in place of the proxy to a daemon */
export const demo = (): Plugin => {
  const serve = ({ config, middlewares, httpServer }: ViteDevServer | PreviewServer) => {
    const answer = handler(config.root, config.logger);
    middlewares.use((request, response, next) => {
      if (!request.url?.startsWith("/api/")) return next();
      answer(request, response).catch(next);
    });
    httpServer?.once("listening", () =>
      config.logger.info("demo: the API is answered from web/demo, no daemon is used")
    );
  };
  return { name: "reseek-demo", configureServer: serve, configurePreviewServer: serve };
};
