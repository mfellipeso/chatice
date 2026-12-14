// A draft row of a table becomes a new record when the user saves it, once its key fields
// (the ones the API needs) are filled.

type Values = Record<string, unknown>

/** New rows: fields they need before they are created, fixed and default values. */
export type Create = { keys: string[]; extra?: Values; defaults?: Values }

const filled = (v: unknown) => v !== undefined && v !== null && v !== ''

/** The first key field still blank, if any. */
export function missing(create: Create, values: Values): string | undefined {
  const all = { ...create.defaults, ...values, ...create.extra }
  return create.keys.find((k) => !filled(all[k]))
}

/** The body that creates the draft, or undefined while a key field is blank. */
export function draftBody(create: Create, values: Values): Values | undefined {
  if (missing(create, values) !== undefined) return undefined
  const all = { ...create.defaults, ...values, ...create.extra }
  return Object.fromEntries(Object.entries(all).filter(([, v]) => v !== null))
}
