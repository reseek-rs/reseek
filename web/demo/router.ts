/**
 * The routes the demo answers, typed against the API's schema so a fixture that no longer fits
 * the daemon's types fails the type check. A route is named by its OpenAPI path, and the
 * document says which status a success is answered with
 */

import type { paths } from "../src/lib/api/schema.d.ts";

type Method = "get" | "put" | "post" | "delete" | "patch";
type Path = keyof paths;

/** The methods the API documents for `P` */
type MethodOf<P extends Path> = {
  [M in Method]: paths[P][M] extends undefined ? never : M;
}[Method];

type Operation<P extends Path, M extends MethodOf<P>> = NonNullable<paths[P][M]>;

type Responses<O> = O extends { responses: infer R } ? R : never;
type JsonOf<R> = R extends { content: { "application/json": infer J } } ? J : never;
type SuccessStatus = 200 | 201 | 202 | 205 | 206 | 207;

/** Every JSON body the route documents for a success */
type Json<P extends Path, M extends MethodOf<P>> = {
  [S in keyof Responses<Operation<P, M>>]: S extends SuccessStatus
    ? JsonOf<Responses<Operation<P, M>>[S]>
    : never;
}[keyof Responses<Operation<P, M>>];

type PathParams<O> = O extends { parameters: { path: infer X } }
  ? X extends Record<string, unknown>
    ? { [K in keyof X]: string }
    : Record<string, never>
  : Record<string, never>;

type RequestBody<O> = O extends { requestBody?: { content: { "application/json": infer B } } }
  ? B
  : undefined;

/** What a route is asked: its path parameters decoded, its query and its JSON body */
export type Asked<P extends Path, M extends MethodOf<P>> = {
  path: PathParams<Operation<P, M>>;
  query: URLSearchParams;
  body: RequestBody<Operation<P, M>>;
};

/** A body that is not JSON, served with its content type and ranges */
export type Bytes = { type: string; body: Uint8Array };

/** Headers a bytes answer carries beside its body, such as the name a download saves as */
export type Headers = Record<string, string>;

/** One answered route; `answer` is typed where the route is made */
export type Route = {
  method: string;
  path: string;
  headers?: (asked: Asked<never, never>) => Headers;
} & (
  | { kind: "json"; answer: (asked: Asked<never, never>) => unknown }
  | { kind: "empty"; answer: (asked: Asked<never, never>) => void }
  | { kind: "bytes"; answer: (asked: Asked<never, never>) => Bytes }
);

/** A route answered with JSON, the body its first documented success carries */
export const json = <P extends Path, M extends MethodOf<P>>(
  method: M,
  path: P,
  // not a site to infer the route from, so an answer that takes nothing is still typed by it
  answer: NoInfer<(asked: Asked<P, M>) => Json<P, M>>
): Route => ({
  method: method.toUpperCase(),
  path,
  kind: "json",
  answer: answer as (asked: Asked<never, never>) => unknown
});

/** A `GET` answered with JSON */
export const get = <P extends Path>(
  path: P,
  answer: NoInfer<(asked: Asked<P, "get" & MethodOf<P>>) => Json<P, "get" & MethodOf<P>>>
): Route => json("get" as "get" & MethodOf<P>, path, answer);

/** A route that only makes a change, answered with no body */
export const empty = <P extends Path, M extends MethodOf<P>>(
  method: M,
  path: P,
  answer: NoInfer<(asked: Asked<P, M>) => void>
): Route => ({
  method: method.toUpperCase(),
  path,
  kind: "empty",
  answer: answer as (asked: Asked<never, never>) => void
});

/** A route answered with bytes of the type `answer` gives */
export const bytes = <P extends Path, M extends MethodOf<P>>(
  method: M,
  path: P,
  answer: NoInfer<(asked: Asked<P, M>) => Bytes>,
  headers?: NoInfer<(asked: Asked<P, M>) => Headers>
): Route => ({
  method: method.toUpperCase(),
  path,
  kind: "bytes",
  answer: answer as (asked: Asked<never, never>) => Bytes,
  headers: headers as Route["headers"]
});
