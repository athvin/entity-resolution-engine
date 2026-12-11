import type { paths } from "./schema";

export type ApiMethod = "get" | "post" | "put" | "patch" | "delete";
export type HttpMethod = ApiMethod | Uppercase<ApiMethod>;

type StripQuery<P extends string> = P extends `${infer Path}?${string}` ? StripQuery<Path> : P;
export type MatchSegments<
  P extends string,
  Template extends string,
> = P extends `${infer ActualHead}/${infer ActualTail}`
  ? Template extends `${infer TemplateHead}/${infer TemplateTail}`
    ? TemplateHead extends `{${string}}`
      ? MatchSegments<ActualTail, TemplateTail>
      : ActualHead extends TemplateHead
        ? MatchSegments<ActualTail, TemplateTail>
        : false
    : false
  : Template extends `{${infer Parameter}}`
    ? Parameter extends `${string}/${string}`
      ? false
      : true
    : P extends Template
      ? true
      : false;

export type OperationFor<P extends string, M extends ApiMethod> = {
  [K in keyof paths]: MatchSegments<StripQuery<P>, K> extends true
    ? M extends keyof paths[K]
      ? NonNullable<paths[K][M]>
      : never
    : MatchSegments<StripQuery<P>, K extends `/v1${infer Rest}` ? `/api${Rest}` : K> extends true
      ? M extends keyof paths[K]
        ? NonNullable<paths[K][M]>
        : never
      : never;
}[keyof paths];

type JsonBody<R> = R extends { content: infer Content }
  ? "application/json" extends keyof Content
    ? Content["application/json"]
    : never
  : never;

export type SuccessBody<Operation> = Operation extends { responses: infer Responses }
  ? "2XX" extends keyof Responses
    ? JsonBody<Responses["2XX"]>
    : 200 extends keyof Responses
      ? JsonBody<Responses[200]>
      : 201 extends keyof Responses
        ? JsonBody<Responses[201]>
        : 202 extends keyof Responses
          ? JsonBody<Responses[202]>
          : 204 extends keyof Responses
            ? undefined
            : never
  : never;

/**
 * BFF routes that deliberately transform rather than relay an upstream body.
 * Keys are route patterns, values come from generated OpenAPI components or a
 * BFF-owned projection. Direct routes never need an entry here.
 */
// eslint-disable-next-line @typescript-eslint/no-empty-object-type -- declaration merging supplies route entries.
export interface BffResponseOverrides {}

type MatchOverrideSegments<
  P extends string,
  Template extends string,
> = P extends `${infer ActualHead}/${infer ActualTail}`
  ? Template extends `${infer TemplateHead}/${infer TemplateTail}`
    ? TemplateHead extends "${string}"
      ? MatchOverrideSegments<ActualTail, TemplateTail>
      : ActualHead extends TemplateHead
        ? MatchOverrideSegments<ActualTail, TemplateTail>
        : false
    : false
  : Template extends "${string}"
    ? true
    : P extends Template
      ? true
      : false;

type OverrideFor<P extends string, M extends ApiMethod> = {
  [K in keyof BffResponseOverrides]: BffResponseOverrides[K] extends readonly [
    infer Path extends string,
    infer Response,
  ]
    ? MatchOverrideSegments<`${M} ${StripQuery<P>}`, Path> extends true
      ? Response
      : M extends "get"
        ? MatchOverrideSegments<StripQuery<P>, Path> extends true
          ? Response
          : never
        : never
    : never;
}[keyof BffResponseOverrides];

export type UpstreamResponse<P extends string, M extends ApiMethod = "get"> = [
  OverrideFor<P, M>,
] extends [never]
  ? SuccessBody<OperationFor<P, M>>
  : OverrideFor<P, M>;
