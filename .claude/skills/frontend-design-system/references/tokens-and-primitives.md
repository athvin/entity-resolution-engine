# Tokens and primitives

## Contents

- Why this file is generated
- How to read the token table
- The generated block: tokens, primitives, and the palette ban

## Why this file is generated

Generated from source by `scripts/skills-check.sh regen` — token names and
values are read out of `frontend/src/app/globals.css`, the primitive list out of
`frontend/src/components/ui/`, the generator settings out of
`frontend/components.json`, and the palette-ban pattern out of
`frontend/eslint.config.mjs`. **Do not hand-edit below the marker.**

Every one of these is a count, a value or a list, which is exactly the category
that goes stale within weeks of being written in prose. A token added to
`globals.css` without a corresponding `@theme inline` entry is invisible to
Tailwind, and that mistake is only obvious if the reference shows both columns —
which it cannot do reliably unless it is derived.

The *reasoning* behind the two deviating tokens lives in `globals.css` as inline
comments and in the skill body. This file carries the values, not the argument.

## How to read the token table

Each row is one semantic token. The **light** and **dark** columns are the raw
`oklch()` values from `:root` and `.dark`. The **utility** column is what
Tailwind exposes because of the `@theme inline` block — a token with no utility
cannot be used in a class name, which is a bug rather than a design choice.

The neutrals are chroma-0 (the middle number `0`). The chroma-bearing rows
are a closed set: `--destructive`, and the `--brand`, `--positive`, `--caution`
and `--negative` families. Any other row with chroma is a palette added at the
token level, where the ESLint rule cannot see it.

<!-- BEGIN GENERATED: design-tokens -->
### Semantic tokens

Values from `:root` and `.dark` in `globals.css`. The **utility** column
is present only when the token has an `@theme inline` entry; a token with no
utility cannot be used in a class name.

| Token | Light | Dark | Utility |
|---|---|---|---|
| `--background` | `oklch(0.995 0 0)` | `oklch(0.145 0 0)` | `*-background` |
| `--foreground` | `oklch(0.145 0 0)` | `oklch(0.985 0 0)` | `*-foreground` |
| `--card` | `oklch(1 0 0)` | `oklch(0.205 0 0)` | `*-card` |
| `--card-foreground` | `oklch(0.145 0 0)` | `oklch(0.985 0 0)` | `*-card-foreground` |
| `--popover` | `oklch(1 0 0)` | `oklch(0.205 0 0)` | `*-popover` |
| `--popover-foreground` | `oklch(0.145 0 0)` | `oklch(0.985 0 0)` | `*-popover-foreground` |
| `--primary` | `oklch(0.514 0.215 264.3)` | `oklch(0.514 0.215 264.3)` | `*-primary` |
| `--primary-foreground` | `oklch(0.985 0 0)` | `oklch(0.985 0 0)` | `*-primary-foreground` |
| `--secondary` | `oklch(0.97 0 0)` | `oklch(0.269 0 0)` | `*-secondary` |
| `--secondary-foreground` | `oklch(0.205 0 0)` | `oklch(0.985 0 0)` | `*-secondary-foreground` |
| `--muted` | `oklch(0.97 0 0)` | `oklch(0.269 0 0)` | `*-muted` |
| `--muted-foreground` | `oklch(0.5 0 0)` | `oklch(0.708 0 0)` | `*-muted-foreground` |
| `--accent` | `oklch(0.97 0 0)` | `oklch(0.269 0 0)` | `*-accent` |
| `--accent-foreground` | `oklch(0.205 0 0)` | `oklch(0.985 0 0)` | `*-accent-foreground` |
| `--destructive` | `oklch(0.505 0.213 27.518)` | `oklch(0.704 0.191 22.216)` | `*-destructive` |
| `--destructive-foreground` | `oklch(0.985 0 0)` | `oklch(0.985 0 0)` | `*-destructive-foreground` |
| `--border` | `oklch(0.922 0 0)` | `oklch(1 0 0 / 10%)` | `*-border` |
| `--input` | `oklch(0.922 0 0)` | `oklch(1 0 0 / 15%)` | `*-input` |
| `--ring` | `oklch(0.581 0.229 263.9)` | `oklch(0.581 0.229 263.9)` | `*-ring` |
| `--brand` | `oklch(0.581 0.229 263.9)` | `oklch(0.581 0.229 263.9)` | `*-brand` |
| `--brand-ink` | `oklch(0.514 0.215 264.3)` | `oklch(0.764 0.12 266.3)` | `*-brand-ink` |
| `--brand-subtle` | `oklch(0.946 0.025 268.8)` | `oklch(0.255 0.059 267)` | `*-brand-subtle` |
| `--positive` | `oklch(0.492 0.118 155.6)` | `oklch(0.828 0.121 160.4)` | `*-positive` |
| `--positive-subtle` | `oklch(0.954 0.022 164.5)` | `oklch(0.258 0.036 164.7)` | `*-positive-subtle` |
| `--caution` | `oklch(0.508 0.108 73.3)` | `oklch(0.843 0.118 81.9)` | `*-caution` |
| `--caution-subtle` | `oklch(0.958 0.032 85.5)` | `oklch(0.267 0.036 83.4)` | `*-caution-subtle` |
| `--negative` | `oklch(0.5 0.182 29.5)` | `oklch(0.805 0.111 26.5)` | `*-negative` |
| `--negative-subtle` | `oklch(0.947 0.023 24.1)` | `oklch(0.239 0.05 32.6)` | `*-negative-subtle` |
| `--skeleton-sheen` | `oklch(0.145 0 0 / 7%)` | `oklch(0.985 0 0 / 10%)` | **none — unreachable from a class name** |

Any row whose Light or Dark value has a non-zero middle number carries
chroma. The closed set is `--destructive` and the `--brand`,
`--positive`, `--caution` and `--negative` families; any other row
with chroma is a palette added at the token level, where the ESLint rule
cannot see it. A **missing** Dark value or an unreachable utility is
likewise a defect rather than a choice.

Non-colour tokens are deliberately not tabulated above. The radius scale
is the one that matters:

```css
--radius: 0.625rem;
--radius-sm: calc(var(--radius) - 4px);
--radius-md: calc(var(--radius) - 2px);
--radius-lg: var(--radius);
--radius-xl: calc(var(--radius) + 4px);
```

### Primitives installed

`src/components/ui/`, with the shadcn generator settings from
`frontend/components.json`:

```json
"style": "new-york",
"rsc": true,
"tsx": true,
"baseColor": "zinc",
"cssVariables": true,
"iconLibrary": "lucide"
```

- `button`
- `card`
- `confirm-typed`
- `dialog`
- `dropdown-menu`
- `input`
- `label`
- `page-header`
- `skeleton`
- `status-chip`
- `toaster`
- `working`

Anything absent from that list is **not** installed. Add it with
`pnpm dlx shadcn@latest add <name>` rather than hand-rolling it, and check
first whether a native element does the job with no new dependency.

### The palette ban

The `no-restricted-syntax` selector in `frontend/eslint.config.mjs` that
rejects Tailwind palette utilities, matched against both `Literal` and
`TemplateElement` nodes:

```
Literal[value=/\\b(bg|text|border|ring|from|via|to|fill|stroke|outline|decoration|shadow|accent|caret|divide|placeholder)-(red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose|slate|gray|zinc|neutral|stone)-[0-9]{2,3}\\b/]
```
<!-- END GENERATED: design-tokens -->
