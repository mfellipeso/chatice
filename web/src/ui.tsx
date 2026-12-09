import { Link, useNavigate, useSearch } from '@tanstack/react-router'
import { useDeferredValue, useEffect, useRef, useState, type ReactNode } from 'react'
import { act, glide, patchRows, write, type Row } from './api'
import { kindOf, parseField } from './fields'
import { useTr } from './i18n'

export const cx = (...names: (string | false | null | undefined)[]) => names.filter(Boolean).join(' ')

const ICONS: Record<string, ReactNode> = {
  trash: <path d="M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14M10 11v6M14 11v6" />,
  plus: <path d="M12 5v14M5 12h14" />,
  search: (
    <>
      <circle cx="11" cy="11" r="7" />
      <path d="m20 20-3.5-3.5" />
    </>
  ),
  open: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="2" />
      <path d="M14 4v16" />
    </>
  ),
  cart: (
    <>
      <path d="M3 4h2l2.4 11h10.8L20.5 8H6.3" />
      <circle cx="9.5" cy="19" r="1.3" />
      <circle cx="17" cy="19" r="1.3" />
    </>
  ),
  card: (
    <>
      <rect x="3" y="5.5" width="18" height="13" rx="2" />
      <path d="M3 10h18M7 15h3" />
    </>
  ),
  bill: (
    <>
      <path d="M6 3h12v18l-3-2-3 2-3-2-3 2Z" />
      <path d="M9 8h6M9 12h6M9 16h3" />
    </>
  ),
  repeat: <path d="M4 11V9a3 3 0 0 1 3-3h12l-3-3M20 13v2a3 3 0 0 1-3 3H5l3 3" />,
  external: <path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5" />,
  filter: <path d="M3 6h18M6 12h12M10 18h4" />,
  check: <path d="M5 12.5l4.5 4.5L19 7.5" />,
  alert: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M12 8v5M12 16.5v.5" />
    </>
  ),
  left: <path d="M15 5l-7 7 7 7" />,
  right: <path d="M9 5l7 7-7 7" />,
  down: <path d="M6 9l6 6 6-6" />,
  pot: (
    <>
      <path d="M5 11a7 6 0 0 1 14 0v3a6 5 0 0 1-3 4.3V20h-3v-1h-2v1H8v-1.7A6 5 0 0 1 5 14Z" />
      <path d="M10 6.5h4M9 4.5h6" />
      <circle cx="15.5" cy="11" r=".6" />
    </>
  ),
  calendar: (
    <>
      <rect x="3" y="5" width="18" height="16" rx="2" />
      <path d="M3 10h18M8 3v4M16 3v4" />
    </>
  ),
  in: <path d="M12 4v13M6 11l6 6 6-6M5 20h14" />,
}

export function Icon({ name }: { name: string }) {
  return (
    <svg className="icon" viewBox="0 0 24 24" aria-hidden="true">
      {ICONS[name]}
    </svg>
  )
}

/** The page title: "what · chatice". */
export function useTitle(what?: string) {
  const { t } = useTr()
  useEffect(() => {
    document.title = what ? what + ' · ' + t('app.title') : t('app.title')
  }, [what, t])
}

/** A Notion-style cell: shows its value; click or tab into it to edit, saved on blur. Enter
 * saves, Escape cancels. A refused value stays marked with the reason. */
export function Cell(props: {
  shown: string
  raw?: string
  label: string
  placeholder?: string
  className?: string
  field?: string
  onSave: (text: string) => unknown
}) {
  const { shown, raw = shown, label, placeholder, className, field, onSave } = props
  const [editing, setEditing] = useState(false)
  const [error, setError] = useState('')
  // While editing, the cell keeps at least the width it had, so its column does not jump.
  const [width, setWidth] = useState<number>()
  const start = (el: HTMLElement) => {
    if (!editing) setWidth(el.getBoundingClientRect().width)
    setEditing(true)
  }
  const cancel = useRef(false)
  const done = async (text: string) => {
    setEditing(false)
    const cancelled = cancel.current
    cancel.current = false
    if (cancelled || text.trim() === raw.trim()) return
    try {
      await onSave(text)
      setError('')
    } catch (e) {
      setError((e as Error).message)
    }
  }
  return (
    <span
      className={cx('cell', className, error && 'invalid')}
      data-field={field}
      data-error={error || undefined}
      data-placeholder={placeholder}
      tabIndex={editing ? -1 : 0}
      role={editing ? undefined : 'textbox'}
      aria-label={editing ? undefined : label}
      style={editing && width ? { minWidth: width } : undefined}
      onFocus={(e) => start(e.currentTarget)}
      onClick={(e) => start(e.currentTarget)}
    >
      {editing ? (
        <input
          autoFocus
          size={1}
          defaultValue={raw}
          aria-label={label}
          aria-invalid={error ? true : undefined}
          placeholder={placeholder}
          onBlur={(e) => done(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') e.currentTarget.blur()
            if (e.key === 'Escape') {
              cancel.current = true
              e.currentTarget.blur()
            }
          }}
        />
      ) : (
        shown
      )}
    </span>
  )
}

/** What a table cell can do with its row: save fields (a draft row keeps them until its key
 * fields are filled, then it is created). */
export type Ctx = {
  /** Saves fields: shown at once, then sent (by PATCH, or by request when given). */
  save: (patch: Row, request?: { method: string; path: string; body?: unknown }) => Promise<unknown>
  draft: boolean
}

/** A cell bound to a row field, shown and parsed by the field's kind (money, day, number). */
export function Field(props: {
  row: Row
  field: string
  ctx: Ctx
  label: string
  placeholder?: string
  className?: string
  value?: unknown
}) {
  const tr = useTr()
  const { row, field, ctx, label, placeholder = '—', className } = props
  const v = props.value ?? row[field]
  const kind = kindOf(field)
  const blank = v === null || v === undefined || v === ''
  const shown = blank ? '' : kind === 'money' ? tr.money(Number(v)) : kind === 'date' ? tr.date(String(v)) : String(v)
  const raw = !blank && kind === 'money' ? tr.decimal(Number(v)) : shown
  return (
    <Cell
      field={field}
      shown={shown}
      raw={raw}
      label={label}
      placeholder={placeholder}
      className={cx(kind === 'money' && 'money', className)}
      onSave={(text) => {
        const parsed = parseField(field, text)
        if (parsed === undefined) throw new Error(tr.t('ui.invalid'))
        return ctx.save({ [field]: parsed })
      }}
    />
  )
}

/** The ink checkbox; its row glides to where it now belongs. */
export function Check({ checked, label, onToggle }: { checked: boolean; label: string; onToggle: () => Promise<unknown> }) {
  return (
    <button type="button" className={cx('check', checked && 'checked')} aria-pressed={checked} aria-label={label} onClick={() => act(glide(onToggle))} />
  )
}

/** The trash button. */
export function Delete({ label, onDelete }: { label: string; onDelete: () => void }) {
  return (
    <button type="button" className="icon-btn danger" aria-label={label} title={label} onClick={onDelete}>
      <Icon name="trash" />
    </button>
  )
}

export function Crumbs({ parent, current }: { parent?: ReactNode; current: string }) {
  const { t } = useTr()
  return (
    <nav className="eyebrow crumbs" aria-label={t('ui.breadcrumb')}>
      <Link to="/" activeOptions={{ exact: true }}>
        {t('nav.home')}
      </Link>
      {parent}
      <span aria-current="page">{current}</span>
    </nav>
  )
}

/** A progress bar filled to pct (0..1). */
export function Meter({ pct, title, className }: { pct: number; title?: string; className?: string }) {
  return (
    <span className={cx('meter', className)} title={title}>
      <span style={{ width: (pct * 100).toFixed(1) + '%' }} />
    </span>
  )
}

/** The page's filters, kept in the URL. */
export type Filters = { month?: string; q?: string; status?: string }

const text = (v: unknown) => (v === undefined || v === null || v === '' ? undefined : String(v))
export const filters = (s: Record<string, unknown>): Filters => ({ month: text(s.month), q: text(s.q), status: text(s.status) })

/** The filters the page's data follows. Deferred: a filter change keeps the current rows on screen
 * while the new query suspends, instead of blanking the page until it loads. */
export function useFilters(): Filters {
  return useDeferredValue(useSearch({ strict: false }) as Filters)
}

export function useSetFilters() {
  const navigate = useNavigate()
  return (patch: Filters) =>
    navigate({ to: '.', replace: true, search: ((prev: Filters) => filters({ ...prev, ...patch })) as never })
}

export type Chip = { value?: string; label: string }

/** The pane toolbar: month picker, expanding search, filter chips, "New". */
export function Toolbar(props: { month?: string; search?: boolean; chips?: Chip[]; onNew?: () => void; newButton?: ReactNode }) {
  const tr = useTr()
  const { t } = tr
  const f = useSearch({ strict: false }) as Filters // not deferred: the controls answer at once
  const set = useSetFilters()
  const [searching, setSearching] = useState(!!f.q)
  const [filtering, setFiltering] = useState(!!f.status)
  return (
    <>
      <div className="pane-toolbar">
        {props.month !== undefined && (
          <form className={cx('month-filter', props.month && 'open')} onSubmit={(e) => e.preventDefault()}>
            <span className="icon-btn" data-toggle-month aria-hidden="true">
              <Icon name="calendar" />
            </span>
            <input
              type="month"
              value={f.month ?? props.month}
              aria-label={t('ui.month')}
              onChange={(e) => set({ month: e.currentTarget.value })}
              onClick={(e) => {
                // The field covers the calendar icon: a click anywhere opens the native picker.
                try {
                  e.currentTarget.showPicker()
                } catch {
                  // no picker for month fields (Firefox): it stays a text field
                }
              }}
            />
          </form>
        )}
        {props.search && (
          <form
            className={cx('toolbar-search', searching && 'open')}
            role="search"
            onSubmit={(e) => {
              e.preventDefault()
              set({ q: String(new FormData(e.currentTarget).get('q') ?? '') })
            }}
          >
            <button type="button" className="icon-btn" aria-label={t('ui.search')} onClick={() => setSearching(!searching)}>
              <Icon name="search" />
            </button>
            <input type="search" name="q" defaultValue={f.q} placeholder={t('ui.search_placeholder')} aria-label={t('ui.search')} autoComplete="off" enterKeyHint="search" />
          </form>
        )}
        {props.chips && (
          <button
            type="button"
            className={cx('icon-btn', f.status && 'active')}
            aria-controls="filters"
            aria-expanded={filtering}
            aria-label={t('ui.filters')}
            onClick={() => setFiltering(!filtering)}
          >
            <Icon name="filter" />
          </button>
        )}
        {props.onNew && (
          <button type="button" className="primary small new-btn" onClick={() => props.onNew!()}>
            <Icon name="plus" />
            {t('ui.new')}
          </button>
        )}
        {props.newButton}
      </div>
      {props.chips && (
        <div className="filter-row" id="filters" hidden={!filtering}>
          <nav className="chips" aria-label={t('ui.filters')}>
            {props.chips.map((c) => (
              <a
                key={c.label}
                href={'?' + new URLSearchParams({ ...(c.value ? { status: c.value } : {}) })}
                aria-current={f.status === c.value ? 'true' : undefined}
                onClick={(e) => {
                  e.preventDefault()
                  set({ status: c.value })
                }}
              >
                {t(c.label)}
              </a>
            ))}
          </nav>
        </div>
      )}
    </>
  )
}

export type Draft = { id: number; values: Row; top: boolean }

// The draft just added, whose first cell gets the focus.
let fresh = 0

/** Rows being added: shown at the end of a table until created. */
export function useDrafts() {
  const [list, setList] = useState<Draft[]>([])
  return {
    list,
    /** A row at the end (the table's foot button). */
    add: () => setList((l) => [...l, { id: (fresh = Date.now()), values: {}, top: false }]),
    /** A row at the top (the toolbar's "New"). */
    addTop: () => setList((l) => [{ id: (fresh = Date.now()), values: {}, top: true }, ...l]),
    drop: (id: number) => setList((l) => l.filter((d) => d.id !== id)),
    patch: (id: number, values: Row) => setList((l) => l.map((d) => (d.id === id ? { ...d, values } : d))),
  }
}

export type Drafts = ReturnType<typeof useDrafts>

export type Col = {
  head: ReactNode
  /** Visually hidden header text. */
  hidden?: boolean
  num?: boolean
  /** The row's header cell (th scope=row). */
  rowHeader?: boolean
  className?: string | ((r: Row) => string | undefined)
  cell: (r: Row, ctx: Ctx) => ReactNode
}

/** A table of a resource's rows with editable cells, a trash button per row (when del says
 * what a row is called) and draft rows, created once their key fields are filled. */
export function Rows(props: {
  resource: string
  rows: Row[]
  cols: Col[]
  rowClass?: (r: Row) => string | undefined
  del?: (r: Row) => { name: string }
  drafts?: Drafts
  /** New rows: fields they need before they are created, fixed and default values. */
  create?: { keys: string[]; extra?: Row; defaults?: Row }
  addLabel?: string
}) {
  const { t } = useTr()
  const { resource, rows, cols, drafts, create } = props
  const ctxOf = (r: Row): Ctx => ({
    draft: false,
    save: (patch, request) => {
      patchRows(resource, r.id, patch)
      return request ? write(request.method, request.path, request.body) : write('PATCH', '/' + resource + '/' + r.id, patch)
    },
  })
  const draftCtx = (d: Draft): Ctx => ({
    draft: true,
    save: async (patch) => {
      const values = { ...d.values, ...patch }
      drafts!.patch(d.id, values)
      const all = { ...create?.defaults, ...values, ...create?.extra }
      if ((create?.keys ?? []).every((k) => all[k] !== undefined && all[k] !== null && all[k] !== '')) {
        await write('POST', '/' + resource, Object.fromEntries(Object.entries(all).filter(([, v]) => v !== null)))
        drafts!.drop(d.id)
      }
    },
  })
  const tds = (r: Row, ctx: Ctx) =>
    cols.map((c, i) => {
      const className = cx(c.num && 'num', typeof c.className === 'function' ? c.className(r) : c.className) || undefined
      return c.rowHeader ? (
        <th key={i} scope="row" className={className}>
          {c.cell(r, ctx)}
        </th>
      ) : (
        <td key={i} className={className}>
          {c.cell(r, ctx)}
        </td>
      )
    })
  // Done rows sink below the open ones (stable: each group keeps the server's order).
  const done = (r: Row) => (props.rowClass?.(r) ?? '').split(' ').includes('done')
  const ordered = [...rows].sort((a, b) => Number(done(a)) - Number(done(b)))
  const draftRows = (top: boolean) =>
    drafts?.list
      .filter((d) => d.top === top)
      .map((d) => (            
              <tr
                key={'draft' + d.id}
                ref={(el) => {
                  if (el && d.id === fresh) {
                    fresh = 0
                    // The first field it needs, else the first one.
                    const key = create?.keys[0]
                    ;(el.querySelector<HTMLElement>('.cell[data-field="' + key + '"]') ?? el.querySelector<HTMLElement>('.cell'))?.focus()
                  }
                }}
              >
                {tds({ ...create?.defaults, ...d.values }, draftCtx(d))}
                {props.del && (
                  <td className="row-actions">
                    <Delete label={t('ui.delete')} onDelete={() => drafts.drop(d.id)} />
                  </td>
                )}
              </tr>
            ))
  return (
    <>
      <div className="table-wrap">
        <table className="rows">
          <thead>
            <tr>
              {cols.map((c, i) => (
                <th key={i} scope="col" className={c.num ? 'num' : undefined}>
                  {c.hidden ? <span className="sr-only">{c.head}</span> : c.head}
                </th>
              ))}
              {props.del && (
                <th scope="col">
                  <span className="sr-only">{t('ui.actions')}</span>
                </th>
              )}
            </tr>
          </thead>
          <tbody>
            {draftRows(true)}
            {ordered.map((r) => (
              <tr key={r.id} className={props.rowClass?.(r)} style={{ viewTransitionName: 'row-' + resource + '-' + r.id }}>
                {tds(r, ctxOf(r))}
                {props.del && (
                  <td className="row-actions">
                    <Delete
                      label={t('ui.delete') + ': ' + props.del(r).name}
                      onDelete={() => act(write('DELETE', '/' + resource + '/' + r.id))}
                    />
                  </td>
                )}
              </tr>
            ))}
            {draftRows(false)}
          </tbody>
        </table>
      </div>
      {drafts && props.addLabel && (
        <button type="button" className="add-row" onClick={() => drafts.add()}>
          <Icon name="plus" />
          {props.addLabel}
        </button>
      )}
    </>
  )
}

/** A select of household members (display names); an old free-text name still shows. */
export function PersonSelect({ value, people, onChange }: { value: string; people: string[]; onChange: (v: string | null) => void }) {
  const { t } = useTr()
  return (
    <select className="tag" aria-label={t('balance.person')} value={value} onChange={(e) => onChange(e.currentTarget.value || null)}>
      <option value="">—</option>
      {people.map((p) => (
        <option key={p} value={p}>
          {p}
        </option>
      ))}
      {value && !people.includes(value) && <option value={value}>{value}</option>}
    </select>
  )
}

/** The hero's totals: [label, value, class]. */
export function Totals({ items }: { items: [string, string, string?][] }) {
  return (
    <div className="hero-side">
      <dl className="totals">
        {items.map(([label, value, cls]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd className={cls}>{value}</dd>
          </div>
        ))}
      </dl>
    </div>
  )
}

export const sum = (rows: Row[], f: (r: Row) => number) => rows.reduce((s, r) => s + f(r), 0)
