/**
 * The contract gate on the mock's write responses (#1354).
 *
 * The mock erserver answers every functional-tier request, so a shape it
 * invents reads as real in every mock-backed tier. On writes nothing checked
 * that shape, and the mock drifted from the server: review decisions answered
 * `applied` with an `assertion_id` where the server answers `staged` with an
 * `action_id`, assertions answered with no apply job, and the UI showed one
 * wording in the functional tier and another in production. #1343 fixed those
 * by hand; this is the check that stops the next one.
 *
 * The authority is the API contract, `src/lib/api/openapi.json`: the server's
 * own generated OpenAPI document, so it cannot disagree with what the server
 * serialises. For each write the mock answered, this finds the contract's
 * operation, takes the response schema for the status it sent, and checks the
 * body against it.
 *
 * A hand-written subset of JSON Schema, because the contract uses only a
 * handful of keywords (`type`, `properties`, `required`, `items`, `$ref`,
 * `anyOf`, `oneOf`, `allOf`, `additionalProperties`, `minimum`), and a
 * validator is a dependency the supply-chain gates would have to clear.
 *
 * Stricter than JSON Schema in one way, on purpose: a property the schema does
 * not declare is a problem unless `additionalProperties` allows it. The server
 * serialises exactly its structs' fields, and those are what the contract
 * declares, so an extra field in a mock response is a field the mock invented
 * (the same defect `mock-fabrication.test.ts` catches on entity rows).
 */
import contract from "../../src/lib/api/openapi.json";

/** One response the mock sent to a write, as its write log recorded it. */
export interface WriteRecord {
  method: string;
  path: string;
  status: number;
  body: unknown;
}

interface Schema {
  type?: string | string[];
  properties?: Record<string, Schema>;
  required?: string[];
  items?: Schema;
  $ref?: string;
  anyOf?: Schema[];
  oneOf?: Schema[];
  allOf?: Schema[];
  additionalProperties?: boolean | Schema;
  minimum?: number;
}

interface Operation {
  responses?: Record<string, { content?: Record<string, { schema?: Schema }> }>;
}

const paths = contract.paths as unknown as Record<string, Record<string, Operation>>;
const schemas = (contract.components as unknown as { schemas: Record<string, Schema> }).schemas;

/** Each contract path as a pattern, most literal first so `/reviews/bulk-resolve` beats `/reviews/{id}`. */
const templates = Object.keys(paths)
  .map((template) => ({
    template,
    pattern: new RegExp(`^${template.replace(/\{[^}]+\}/g, "[^/]+")}$`),
    literals: template.split("/").filter((segment) => !segment.startsWith("{")).length,
  }))
  .sort((a, b) => b.literals - a.literals);

/**
 * The contract's template for a request path. The mock spells custom methods
 * Google-style (`reviews/{id}:resolve`); the contract spells them as a path
 * segment (`reviews/{id}/resolve`), which is what the server's path normalizer
 * routes them to.
 */
export function contractTemplate(path: string): string | null {
  const normalized = path.replaceAll(":", "/");
  return templates.find(({ pattern }) => pattern.test(normalized))?.template ?? null;
}

/** The response schema the contract declares for a status: exact, then `2XX`, then `default`. */
function responseSchema(operation: Operation, status: number): Schema | null | undefined {
  const responses = operation.responses ?? {};
  for (const key of [String(status), `${String(status)[0] ?? ""}XX`, "default"]) {
    if (key in responses) {
      return responses[key]?.content?.["application/json"]?.schema ?? null;
    }
  }
  return undefined;
}

function resolveRef(ref: string): Schema {
  const name = ref.replace("#/components/schemas/", "");
  const target = schemas[name];
  if (!target) throw new Error(`the contract has no schema ${ref}`);
  return target;
}

/** The parts of an `allOf`, as one schema: their properties and requirements together. */
function mergeAllOf(parts: Schema[]): Schema {
  const merged: Schema = { properties: {}, required: [] };
  for (const raw of parts) {
    const part = raw.$ref ? resolveRef(raw.$ref) : raw;
    const flat = part.allOf ? mergeAllOf(part.allOf) : part;
    if (flat.type !== undefined) merged.type = flat.type;
    Object.assign(merged.properties ?? {}, flat.properties ?? {});
    merged.required = [...(merged.required ?? []), ...(flat.required ?? [])];
    if (flat.additionalProperties !== undefined) {
      merged.additionalProperties = flat.additionalProperties;
    }
  }
  return merged;
}

function jsonType(value: unknown): string {
  if (value === null) return "null";
  if (Array.isArray(value)) return "array";
  if (typeof value === "number") return Number.isInteger(value) ? "integer" : "number";
  return typeof value;
}

/** Every way `value` differs from `schema`, each with the path to where. Empty when it fits. */
export function shapeProblems(value: unknown, schema: Schema, at = "$"): string[] {
  if (schema.$ref) return shapeProblems(value, resolveRef(schema.$ref), at);
  // An `allOf` is one object made of its parts, so a field one part declares
  // is declared for all of them: merged first, then checked once. Checked
  // part by part, each part would report the other's fields as invented.
  if (schema.allOf) return shapeProblems(value, mergeAllOf(schema.allOf), at);
  const choices = schema.anyOf ?? schema.oneOf;
  if (choices) {
    const tried = choices.map((choice) => shapeProblems(value, choice, at));
    if (tried.some((problems) => problems.length === 0)) return [];
    // The nearest miss says the most about what is wrong.
    const nearest = tried.reduce((best, problems) =>
      problems.length < best.length ? problems : best,
    );
    return [`${at}: matches none of the contract's ${String(choices.length)} shapes`, ...nearest];
  }

  const problems: string[] = [];
  if (schema.type !== undefined) {
    const allowed = Array.isArray(schema.type) ? schema.type : [schema.type];
    const actual = jsonType(value);
    const fits = allowed.includes(actual) || (actual === "integer" && allowed.includes("number"));
    if (!fits) return [`${at}: is ${actual}, the contract says ${allowed.join(" | ")}`];
  }
  if (typeof value === "number" && schema.minimum !== undefined && value < schema.minimum) {
    problems.push(`${at}: ${String(value)} is below the minimum ${String(schema.minimum)}`);
  }
  if (Array.isArray(value) && schema.items) {
    const items = schema.items;
    value.forEach((item, index) => {
      problems.push(...shapeProblems(item, items, `${at}[${String(index)}]`));
    });
  }
  if (jsonType(value) === "object" && (schema.properties || schema.required)) {
    const record = value as Record<string, unknown>;
    const declared = schema.properties ?? {};
    for (const key of schema.required ?? []) {
      if (!(key in record)) problems.push(`${at}.${key}: required by the contract, missing`);
    }
    for (const [key, field] of Object.entries(record)) {
      const fieldSchema = declared[key];
      if (fieldSchema) {
        problems.push(...shapeProblems(field, fieldSchema, `${at}.${key}`));
      } else if (typeof schema.additionalProperties === "object") {
        problems.push(...shapeProblems(field, schema.additionalProperties, `${at}.${key}`));
      } else if (schema.additionalProperties !== true) {
        problems.push(`${at}.${key}: not in the contract (a field the mock invented)`);
      }
    }
  }
  return problems;
}

/** Every way one recorded write response differs from the contract. */
export function writeProblems(record: WriteRecord): string[] {
  // The mock also stands in for Anthropic's API (`/anthropic/...`), which this
  // contract does not describe; only the erserver's own `/v1` is checked.
  if (!record.path.startsWith("/v1/")) return [];
  const template = contractTemplate(record.path);
  // Named by the contract's template, not the request's ids, so one problem
  // reads once however many requests hit it.
  const where = `${record.method} ${template ?? record.path} → ${String(record.status)}`;
  if (template === null) return [`${where}: the contract has no such path`];
  const operation = paths[template]?.[record.method.toLowerCase()];
  if (!operation) return [`${where}: the contract has no ${record.method} on ${template}`];
  const schema = responseSchema(operation, record.status);
  if (schema === undefined) {
    return [`${where}: the contract declares no ${String(record.status)} for ${template}`];
  }
  // A declared status with no body schema (most error codes) has nothing to check.
  if (schema === null) return [];
  return shapeProblems(record.body, schema).map((problem) => `${where}: ${problem}`);
}
