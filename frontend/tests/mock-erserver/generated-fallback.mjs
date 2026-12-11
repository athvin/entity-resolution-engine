import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const document = JSON.parse(
  readFileSync(resolve(process.cwd(), "src/lib/api/openapi.json"), "utf8"),
);
const METHODS = new Set(["get", "post", "put", "patch", "delete"]);

function regexFor(template) {
  const parts = template.split(/(\{[^}]+\})/);
  const source = parts
    .map((part) => (part.startsWith("{") ? "([^/]+)" : part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")))
    .join("");
  return new RegExp(`^${source}$`);
}

function success(operation) {
  const responses = operation.responses ?? {};
  const [status, response] =
    Object.entries(responses).find(([code]) => code === "2XX") ??
    Object.entries(responses).find(([code]) => /^2\d\d$/.test(code)) ??
    [];
  if (!response) return { status: 204, body: undefined };
  const content = response.content?.["application/json"];
  return { status: status === "2XX" ? 200 : Number(status), schema: content?.schema };
}

export const generatedRoutes = Object.entries(document.paths).flatMap(([template, item]) =>
  Object.entries(item)
    .filter(([method]) => METHODS.has(method))
    .map(([method, operation]) => ({
      template,
      method: method.toUpperCase(),
      regex: regexFor(template),
      ...success(operation),
    })),
);

function dereference(schema) {
  if (!schema?.$ref) return schema;
  const ref = schema.$ref;
  if (!ref.startsWith("#/")) throw new Error(`generated mock cannot resolve ${ref}`);
  return ref
    .slice(2)
    .split("/")
    .reduce((value, key) => value?.[key], document);
}

export function sampleForSchema(input) {
  const schema = dereference(input) ?? {};
  if (schema.enum?.length) return schema.enum[0];
  if (schema.allOf) {
    return Object.assign({}, ...schema.allOf.map((part) => sampleForSchema(part)));
  }
  const alternatives = schema.anyOf ?? schema.oneOf;
  if (alternatives?.length) return sampleForSchema(alternatives[0]);
  const type = Array.isArray(schema.type)
    ? schema.type.find((value) => value !== "null")
    : schema.type;
  if (type === "object" || schema.properties) {
    const required = new Set(schema.required ?? []);
    return Object.fromEntries(
      Object.entries(schema.properties ?? {})
        .filter(([name]) => required.has(name))
        .map(([name, value]) => [name, sampleForSchema(value)]),
    );
  }
  if (type === "array") return [sampleForSchema(schema.items)];
  if (type === "string") {
    if (schema.format === "date-time") return "2026-01-01T00:00:00Z";
    if (schema.format === "date") return "2026-01-01";
    return "er-mock";
  }
  if (type === "integer" || type === "number") return 1;
  if (type === "boolean") return true;
  if (type === "null") return null;
  return {};
}

export function generatedResponse(method, path) {
  const route = generatedRoutes.find(
    (candidate) => candidate.method === method && candidate.regex.test(path),
  );
  if (!route) return undefined;
  if (route.status === 204 && route.schema === undefined) {
    return { status: route.status, body: route.body, generated: true };
  }
  if (route.schema === undefined) {
    return {
      status: 501,
      body: { detail: `generated mock has no JSON fixture for ${method} ${path}` },
      generated: true,
    };
  }
  return { status: route.status, body: sampleForSchema(route.schema), generated: true };
}
