export interface GeneratedRoute {
  template: string;
  method: string;
  regex: RegExp;
  status: number;
  body?: unknown;
  schema?: unknown;
}
export const generatedRoutes: GeneratedRoute[];
export function sampleForSchema(schema: unknown): unknown;
export function generatedResponse(
  method: string,
  path: string,
): { status: number; body: unknown; generated: true } | undefined;
