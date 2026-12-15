import { Link, useNavigate, useSearch } from '@tanstack/react-router'
import { cn } from 'cn'
import { Calendar as CalendarIcon, CalendarDays, Check as CheckIcon, ChevronLeft, ChevronRight, ListFilter, Plus, Search, Trash2 } from 'lucide-react'
import { Fragment, useDeferredValue, useId, useRef, useState, type ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { act, api, glide, list, patchRows, write, type Row } from './api'
import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList, CommandSeparator } from './components/ui/command'
import { Breadcrumb, BreadcrumbItem, BreadcrumbLink, BreadcrumbList, BreadcrumbPage, BreadcrumbSeparator } from './components/ui/breadcrumb'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from './components/ui/alert-dialog'
import { AlertDialogClose } from '@ui-sdk/react/alert-dialog'
import { Button } from './components/ui/button'
import { Calendar } from './components/ui/calendar'
import { Popover, PopoverContent, PopoverTrigger } from './components/ui/popover'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from './components/ui/select'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from './components/ui/table'
import { ToggleGroup, ToggleGroupItem } from './components/ui/toggle-group'
import { Checkbox } from './components/ui/checkbox'
import { Input } from './components/ui/input'
import { Tooltip, TooltipContent, TooltipTrigger } from './components/ui/tooltip'
import { Textarea as TextField } from '@ui-sdk/react/textarea'
import { draftBody, missing, type Create } from './drafts'
import { chips, isNewCategory, kindOf, maskDate, maskMoney, parseField, pasteMoney, filters, picked, saveText, scoped, toggle, type Filters } from './fields'
import { thisMonth, useTr } from './i18n'

/** "None" or "all" as a pickable Select or ToggleGroup item (a null Select value means nothing picked, not "none"). */
export const EMPTY = '*'

/** A Notion-style cell: a textarea that shows its value, styled as text until it is hovered or
 * focused; saved on blur. Enter saves, Escape cancels. A refused value stays marked with the reason. */
function Cell(props: {
  shown: string
  raw?: string
  label: string
  placeholder?: string
  className?: string
  field?: string
  onSave: (text: string) => unknown
  /** Enter, once the value saved (a draft row is then created). */
  onEnter?: () => void
}) {
  const { shown, raw = shown, label, placeholder, className, field, onSave, onEnter } = props
  const { locale } = useTr()
  // Money and dates are formatted as they are typed (money digits are cents).
  const kind = field === undefined ? 'text' : kindOf(field)
  const money = kind === 'money'
  const date = kind === 'date'
  const [editing, setEditing] = useState(false)
  const [error, setError] = useState('')
  const [draft, setDraft] = useState('')
  const errorId = useId()
  const cancel = useRef(false)
  const enter = useRef(false)
  const done = async (text: string) => {
    setEditing(false)
    const cancelled = cancel.current
    const entered = enter.current
    cancel.current = enter.current = false
    if (cancelled) return
    const err = await saveText(text, raw, onSave)
    setError(err)
    if (!err && entered) onEnter?.()
  }
  return (
    <span className="cell-box">
      <TextField
        autoResize
        rows={1}
        className={cn('cell', className, error && 'invalid')}
        data-field={field}
        aria-label={label}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? errorId : undefined}
        placeholder={placeholder}
        inputMode={money || date ? 'numeric' : undefined}
        value={editing ? draft : shown}
        onFocus={(e) => {
          const el = e.currentTarget
          setDraft(raw)
          setEditing(true)
          // the raw value replaces the shown one: the caret goes after it
          requestAnimationFrame(() => el.setSelectionRange(el.value.length, el.value.length))
        }}
        onValueChange={(value, details) => {
          const text = value.replace(/\n/g, ' ')
          // a pasted amount is read as written; typed digits fill from the cents
          const pasted = (details.event as InputEvent | undefined)?.inputType === 'insertFromPaste'
          setDraft(money ? (pasted ? pasteMoney(text, locale) : maskMoney(text, locale)) : date ? maskDate(text, locale, pasted) : text)
        }}
        onBlur={(e) => done(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault()
            enter.current = true
            e.currentTarget.blur()
          }
          if (e.key === 'Escape') {
            cancel.current = true
            e.currentTarget.blur()
          }
        }}
      />
      {error && (
        <span id={errorId} className="cell-error">
          {error}
        </span>
      )}
    </span>
  )
}

/** What a table cell can do with its row: save fields (a draft row keeps them until it is
 * saved with its button or Enter). */
export type Ctx = {
  /** Saves fields: shown at once, then sent (by PATCH, or by request when given). */
  save: (patch: Row, request?: { method: string; path: string; body?: unknown }) => Promise<unknown>
  draft: boolean
  /** A draft row: creates it (Enter in a cell, once the cell saved). */
  submit?: () => void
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
  const cell = (
    <Cell
      field={field}
      shown={shown}
      raw={raw}
      label={label}
      placeholder={placeholder}
      className={className}
      onSave={(text) => {
        const parsed = parseField(field, text)
        if (parsed === undefined) throw new Error(tr.t('ui.invalid'))
        return ctx.save({ [field]: parsed })
      }}
      onEnter={ctx.submit}
    />
  )
  if (kind !== 'date') return cell
  return (
    <span className="date-cell">
      {cell}
      <DatePick value={blank ? undefined : String(v)} label={label} onPick={(day) => act(ctx.save({ [field]: day }))} />
    </span>
  )
}

// The year select otherwise stops ten years from the month shown: bills and installments run later.
const LAST_DAY = new Date().getFullYear() + 10 + '-12-31'

/** A calendar for a date cell: the day picked is saved (typing in the cell still works). */
function DatePick({ value, label, onPick }: { value?: string; label: string; onPick: (day: string) => void }) {
  const tr = useTr()
  const [open, setOpen] = useState(false)
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger render={<Button type="button" variant="ghost" size="icon-xs" className="date-pick text-muted-foreground" aria-label={tr.t('ui.pick_date') + ': ' + label} />}>
        <CalendarDays />
      </PopoverTrigger>
      <PopoverContent className="w-auto p-0" align="start">
        <Calendar
          // caption-side is inherited from the table the cell sits in
          className="caption-top"
          locale={tr.locale}
          captionLayout="dropdown"
          monthFormat="short"
          value={value ?? null}
          max={LAST_DAY}
          onValueChange={(d) => {
            if (typeof d === 'string') onPick(d)
            setOpen(false)
          }}
        />
      </PopoverContent>
    </Popover>
  )
}

/** The toolbar's month: a year of months in a popover. Optional ones can go back to all months. */
function MonthPicker({ value, optional, onChange }: { value?: string; optional: boolean; onChange: (month?: string) => void }) {
  const tr = useTr()
  const { t } = tr
  const [open, setOpen] = useState(false)
  const [year, setYear] = useState(0)
  const shown = Number((value || thisMonth()).slice(0, 4))
  return (
    <Popover
      open={open}
      onOpenChange={(o) => {
        setOpen(o)
        if (o) setYear(shown)
      }}
    >
      {value ? (
        <PopoverTrigger render={<Button type="button" variant="outline" size="sm" className="mr-1" aria-label={t('ui.month') + ': ' + tr.month(value)} />}>
          <CalendarIcon />
          {tr.month(value)}
        </PopoverTrigger>
      ) : (
        <PopoverTrigger render={<Button type="button" variant="ghost" size="icon" className="text-muted-foreground" aria-label={t('ui.month')} />}>
          <CalendarIcon />
        </PopoverTrigger>
      )}
      <PopoverContent className="w-64" align="end">
        <div className="flex items-center justify-between">
          <Button type="button" variant="ghost" size="icon-sm" aria-label={t('ui.prev_year')} onClick={() => setYear(year - 1)}>
            <ChevronLeft />
          </Button>
          <span className="text-sm font-medium">{year}</span>
          <Button type="button" variant="ghost" size="icon-sm" aria-label={t('ui.next_year')} onClick={() => setYear(year + 1)}>
            <ChevronRight />
          </Button>
        </div>
        <ToggleGroup
          size="sm"
          spacing={1}
          aria-label={t('ui.month')}
          className="mt-2 grid w-full grid-cols-3"
          value={value ? [value] : []}
          onValueChange={(v) => {
            // pressing the current month again closes the picker
            const ym = v[0] ?? value
            if (ym) onChange(ym)
            setOpen(false)
          }}
        >
          {Array.from({ length: 12 }, (_, i) => {
            const ym = thisMonth(new Date(year, i, 1))
            return (
              <ToggleGroupItem key={ym} value={ym} aria-label={tr.month(ym)} className="w-full data-pressed:bg-primary data-pressed:text-primary-foreground">
                {tr.shortMonth(ym)}
              </ToggleGroupItem>
            )
          })}
        </ToggleGroup>
        {optional && value && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            className="mt-1 w-full"
            onClick={() => {
              onChange(undefined)
              setOpen(false)
            }}
          >
            {t('ui.all_months')}
          </Button>
        )}
      </PopoverContent>
    </Popover>
  )
}

/** A row's header cell: reads like the other cells (shadcn's header cell is bold and never wraps). */
export function RowHead({ className, ...props }: React.ComponentProps<typeof TableHead>) {
  return <TableHead scope="row" className={cn('font-normal whitespace-normal', className)} {...props} />
}

/** A row's done checkbox; its row glides to where it now belongs. */
export function Check({ checked, label, onToggle }: { checked: boolean; label: string; onToggle: () => Promise<unknown> }) {
  return <Checkbox checked={checked} aria-label={label} onCheckedChange={() => act(glide(onToggle))} className="size-5" />
}

/** A tooltip on a control (its own name stays its aria-label). */
export function Hint({ label, children }: { label: string; children: React.ReactElement }) {
  return (
    <Tooltip>
      <TooltipTrigger render={children} />
      <TooltipContent>{label}</TooltipContent>
    </Tooltip>
  )
}

/** The trash button. It asks first (detail: what else goes with it); ask={false} for an unsaved row. */
export function Delete({ label, onDelete, name, detail, ask = true }: { label: string; onDelete: () => void; name?: string; detail?: string; ask?: boolean }) {
  const { t } = useTr()
  const button = (
    <Button type="button" variant="ghost" size="icon" className="text-muted-foreground hover:text-destructive" aria-label={label} onClick={ask ? undefined : onDelete}>
      <Trash2 />
    </Button>
  )
  if (!ask) return <Hint label={label}>{button}</Hint>
  return (
    <AlertDialog>
      <Hint label={label}>
        <AlertDialogTrigger render={button} />
      </Hint>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{t('ui.confirm_delete')}</AlertDialogTitle>
          <AlertDialogDescription>
            {name && <span className="block break-words text-foreground">{name}</span>}
            {detail ?? t('ui.cannot_undo')}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{t('ui.cancel')}</AlertDialogCancel>
          <AlertDialogClose render={<AlertDialogAction variant="destructive" />} onClick={onDelete}>
            <Trash2 />
            {t('ui.delete')}
          </AlertDialogClose>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}

// The "create" item always stays: the others match the typed text anywhere in their name.
const NEW = '\u0000new'
const keepNew = (item: { value: string; label: string }, query: string) => item.value === NEW || item.label.toLowerCase().includes(query.trim().toLowerCase())

/** A category cell: pick one already in use (most used first) or type a new one. */
export function CategoryField({ row, ctx, label }: { row: Row; ctx: Ctx; label: string }) {
  const { t } = useTr()
  const [open, setOpen] = useState(false)
  const [search, setSearch] = useState('')
  const used = (useQuery({ ...list('categories'), enabled: open }).data?.data ?? []) as unknown as string[]
  const value: string = row.category ?? ''
  const typed = search.trim()
  const isNew = isNewCategory(typed, used)
  const pick = (v: string | null) => {
    setOpen(false)
    setSearch('')
    if ((v ?? '') !== value) act(ctx.save({ category: v }))
  }
  return (
    <Popover
      open={open}
      onOpenChange={(o) => {
        setOpen(o)
        if (!o) setSearch('')
      }}
    >
      <PopoverTrigger className="cell text-left" data-field="category" data-placeholder="—" aria-label={label}>
        {value}
      </PopoverTrigger>
      <PopoverContent className="w-60 p-0" align="start">
        <Command query={search} onQueryChange={setSearch} filter={keepNew}>
          <CommandInput placeholder={t('category.search')} />
          {!isNew && <CommandEmpty>{t('category.empty')}</CommandEmpty>}
          <CommandList>
            <CommandGroup>
              {used.map((c) => (
                <CommandItem key={c} value={c} label={c} onSelect={() => pick(c)}>
                  <CheckIcon className={c === value ? 'opacity-100' : 'opacity-0'} />
                  {c}
                </CommandItem>
              ))}
            </CommandGroup>
            {isNew && (
              <CommandGroup>
                <CommandItem value={NEW} label={typed} onSelect={() => pick(typed)}>
                  <Plus />
                  {t('category.create').replace('{name}', typed)}
                </CommandItem>
              </CommandGroup>
            )}
            {value && !typed && (
              <>
                <CommandSeparator />
                <CommandGroup>
                  <CommandItem value={'\u0000clear'} onSelect={() => pick(null)}>
                    {t('category.clear')}
                  </CommandItem>
                </CommandGroup>
              </>
            )}
          </CommandList>
        </Command>
      </PopoverContent>
    </Popover>
  )
}

/** The "open" button of a name cell, shown on row hover. */
export function OpenButton(props: React.ComponentProps<typeof Button>) {
  return (
    <Button variant="outline" className="open-btn" {...props} />
  )
}
export function Crumbs({ parent, current }: { parent?: ReactNode; current: string }) {
  const { t } = useTr()
  const links = [
    <Link key="home" to="/" activeOptions={{ exact: true }}>
      {t('nav.home')}
    </Link>,
    parent,
  ].filter(Boolean)
  return (
    <Breadcrumb aria-label={t('ui.breadcrumb')} className="mb-5">
      <BreadcrumbList>
        {links.map((l, i) => (
          <Fragment key={i}>
            <BreadcrumbItem>
              <BreadcrumbLink render={l as React.ReactElement} />
            </BreadcrumbItem>
            <BreadcrumbSeparator />
          </Fragment>
        ))}
        <BreadcrumbItem>
          <BreadcrumbPage>{current}</BreadcrumbPage>
        </BreadcrumbItem>
      </BreadcrumbList>
    </Breadcrumb>
  )
}


/** The filters the page's data follows. Deferred: a filter change keeps the current rows on screen
 * while the new query suspends, instead of blanking the page until it loads. */
/** The page's filters, or a pane's (see Toolbar's scope). */
export function useFilters(scope?: string): Filters {
  return scoped(useDeferredValue(useSearch({ strict: false }) as Filters), scope)
}

function useSetFilters() {
  const navigate = useNavigate()
  return (patch: Filters) =>
    navigate({ to: '.', replace: true, search: ((prev: Filters) => filters({ ...prev, ...patch })) as never })
}

type Chip = { value?: string; label: string }

/** The pane toolbar: month picker, expanding search, filters (chips, category, person), "New".
 * Every filter lives in the URL and goes to the API: the database does the filtering. */
export function Toolbar(props: {
  month?: string
  search?: boolean
  chips?: Chip[]
  categories?: boolean
  people?: boolean
  /** A pane with filters of its own on a page with others: they are kept under this name. */
  scope?: string
  onNew?: () => void
}) {
  const tr = useTr()
  const { t } = tr
  const f = scoped(useSearch({ strict: false }) as Filters, props.scope) // not deferred: the controls answer at once
  const key = (k: string) => (props.scope ? props.scope + '.' + k : k)
  const set = useSetFilters()
  const [searching, setSearching] = useState(!!f.q)
  const active = !!(f.status || f.category || f.person)
  const [filtering, setFiltering] = useState(active)
  const hasFilters = !!(props.chips || props.categories || props.people)
  const categories = (useQuery({ ...list('categories'), enabled: !!props.categories && filtering }).data?.data ?? []) as unknown as string[]
  const people = useQuery({ queryKey: ['people'], queryFn: () => api<string[]>('/people'), enabled: !!props.people && filtering }).data ?? []
  return (
    <>
      <div className="pane-toolbar">
        {props.month !== undefined && <MonthPicker value={f.month ?? (props.month || undefined)} optional={props.month === ''} onChange={(month) => set({ month })} />}
        {props.search && (
          <form
            className={cn('toolbar-search', searching && 'open')}
            role="search"
            onSubmit={(e) => {
              e.preventDefault()
              set({ [key('q')]: String(new FormData(e.currentTarget).get('q') ?? '') })
            }}
          >
            <Button type="button" variant="ghost" size="icon" className="text-muted-foreground" aria-label={t('ui.search')} onClick={() => setSearching(!searching)}>
              <Search />
            </Button>
            <Input type="search" name="q" className={cn('transition-[width,opacity] duration-150', searching ? 'w-full' : 'w-0 min-w-0 border-0 px-0 opacity-0')} defaultValue={f.q} placeholder={t('ui.search_placeholder')} aria-label={t('ui.search')} autoComplete="off" enterKeyHint="search" />
          </form>
        )}
        {hasFilters && (
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className={cn('text-muted-foreground aria-expanded:text-brand', active && 'text-brand')}
            aria-controls={key('filters')}
            aria-expanded={filtering}
            aria-label={t('ui.filters')}
            onClick={() => setFiltering(!filtering)}
          >
            <ListFilter />
          </Button>
        )}
        {props.onNew && (
          <Button type="button" size="sm" className="ml-2" onClick={() => props.onNew!()}>
            <Plus />
            {t('ui.new')}
          </Button>
        )}
      </div>
      {hasFilters && (
        <div className="filter-row" id={key('filters')} hidden={!filtering}>
          {props.categories && (
            <MultiFilter label={t('ledger.category')} value={f.category} options={categories} onChange={(category) => set({ [key('category')]: category })} />
          )}
          {props.people && <MultiFilter label={t('balance.person')} value={f.person} options={people} onChange={(person) => set({ [key('person')]: person })} />}
          {props.chips && (
          <ToggleGroup
            multiple
            variant="outline"
            size="sm"
            aria-label={t('ui.filters')}
            value={f.status ? picked(f.status) : [EMPTY]}
            onValueChange={(v) => set({ [key('status')]: chips(f.status, v, EMPTY) })}
          >
            {props.chips.map((c) => (
              <ToggleGroupItem key={c.label} value={c.value ?? EMPTY}>
                {t(c.label)}
              </ToggleGroupItem>
            ))}
          </ToggleGroup>
          )}
        </div>
      )}
    </>
  )
}

/** A filter of several values picked from a list (none picked: all), searchable. */
function MultiFilter(props: { label: string; value?: string; options: string[]; onChange: (v?: string) => void }) {
  const { t } = useTr()
  const { label, value, options, onChange } = props
  const chosen = picked(value)
  // values no longer in the list still show, so they can be unpicked
  const all = [...options, ...chosen.filter((c) => !options.includes(c))]
  return (
    <Popover>
      <PopoverTrigger render={<Button type="button" variant="outline" size="sm" className={cn('font-normal', chosen.length && 'text-brand')} />}>
        <ListFilter />
        {label}
        {chosen.length > 0 && <span className="rounded-sm bg-accent px-1 text-xs tabular-nums">{chosen.length === 1 ? chosen[0] : chosen.length}</span>}
      </PopoverTrigger>
      <PopoverContent className="w-60 p-0" align="start">
        <Command>
          <CommandInput placeholder={t('ui.search_placeholder')} />
          <CommandEmpty>{t('filter.none')}</CommandEmpty>
          <CommandList>
            <CommandGroup>
              {all.map((o) => (
                <CommandItem key={o} value={o} onSelect={() => onChange(toggle(value, o))}>
                  <span className={cn('flex size-4 items-center justify-center rounded-[4px] border', chosen.includes(o) ? 'border-primary bg-primary text-primary-foreground' : 'border-input')}>
                    {chosen.includes(o) && <CheckIcon className="size-3 text-current" />}
                  </span>
                  {o}
                </CommandItem>
              ))}
            </CommandGroup>
            {chosen.length > 0 && (
              <>
                <CommandSeparator />
                <CommandGroup>
                  <CommandItem value={'\u0000clear'} onSelect={() => onChange(undefined)} className="justify-center">
                    {t('filter.clear')}
                  </CommandItem>
                </CommandGroup>
              </>
            )}
          </CommandList>
        </Command>
      </PopoverContent>
    </Popover>
  )
}

/** A click anywhere in a table cell edits its value, not only a click on the text. */
function editCell(e: React.MouseEvent<HTMLElement>) {
  // React bubbles clicks from portals (a cell's date picker) through the cell: those are not for it.
  if (!e.currentTarget.contains(e.target as Node)) return
  if ((e.target as Element).closest('.cell, button, a, textarea, input, [role="combobox"]')) return
  e.currentTarget.querySelector<HTMLElement>('.cell')?.focus()
}

type Draft = { id: number; values: Row; top: boolean }

// The draft just added, whose first cell gets the focus.
let fresh = 0

/** Rows being added: shown at the end of a table until saved. */
export function useDrafts() {
  const [list, setList] = useState<Draft[]>([])
  // The values as typed, read when a draft is saved right after a cell (Enter), before a render.
  const latest = useRef(new Map<number, Row>())
  // Drafts being created, so a second Enter or click does not create them twice.
  const saving = useRef(new Set<number>())
  return {
    list,
    /** False when the draft is already being created; else marks it so until released. */
    claim: (id: number) => !saving.current.has(id) && !!saving.current.add(id),
    release: (id: number) => saving.current.delete(id),
    values: (id: number) => latest.current.get(id) ?? {},
    /** A row at the end (the table's foot button). */
    add: () => setList((l) => [...l, { id: (fresh = Date.now()), values: {}, top: false }]),
    /** A row at the top (the toolbar's "New"). */
    addTop: () => setList((l) => [{ id: (fresh = Date.now()), values: {}, top: true }, ...l]),
    drop: (id: number) => {
      latest.current.delete(id)
      setList((l) => l.filter((d) => d.id !== id))
    },
    patch: (id: number, fields: Row) => {
      const values = { ...latest.current.get(id), ...fields }
      latest.current.set(id, values)
      setList((l) => l.map((d) => (d.id === id ? { ...d, values } : d)))
    },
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
 * what a row is called) and draft rows, created when saved (their check button, or Enter in a
 * cell) once their key fields are filled. */
export function Rows(props: {
  resource: string
  rows: Row[]
  cols: Col[]
  rowClass?: (r: Row) => string | undefined
  del?: (r: Row) => { name: string; detail?: string }
  drafts?: Drafts
  create?: Create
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
    save: async (patch) => drafts!.patch(d.id, patch),
    submit: () => saveDraft(d, document.querySelector('tr[data-draft="' + d.id + '"]')),
  })
  /** Creates a draft, or takes the user to the key field still blank. */
  const saveDraft = (d: Draft, row: HTMLElement | null) => {
    const spec = create ?? { keys: [] }
    const values = drafts!.values(d.id)
    const body = draftBody(spec, values)
    if (!body) {
      row?.querySelector<HTMLElement>('.cell[data-field="' + missing(spec, values) + '"]')?.focus()
      return
    }
    if (!drafts!.claim(d.id)) return
    act(
      write('POST', '/' + resource, body)
        .then(() => drafts!.drop(d.id))
        .finally(() => drafts!.release(d.id)),
    )
  }
  const tds = (r: Row, ctx: Ctx) =>
    cols.map((c, i) => {
      const className = cn(c.num && 'num', typeof c.className === 'function' ? c.className(r) : c.className) || undefined
      const C = c.rowHeader ? RowHead : TableCell
      return (
        <C key={i} className={className} onClick={editCell}>
          {c.cell(r, ctx)}
        </C>
      )
    })
  // Done rows sink below the open ones (stable: each group keeps the server's order).
  const done = (r: Row) => (props.rowClass?.(r) ?? '').split(' ').includes('done')
  const ordered = [...rows].sort((a, b) => Number(done(a)) - Number(done(b)))
  const draftRows = (top: boolean) =>
    drafts?.list
      .filter((d) => d.top === top)
      .map((d) => (
        <TableRow
          key={'draft' + d.id}
          className="draft"
          data-draft={d.id}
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
            <TableCell className="row-actions">
              <span className="inline-flex">
                <Hint label={t('ui.save') + ' (Enter)'}>
                  <Button type="button" variant="ghost" size="icon" className="text-ok" aria-label={t('ui.save')} onClick={(e) => saveDraft(d, e.currentTarget.closest('tr'))}>
                    <CheckIcon />
                  </Button>
                </Hint>
                <Delete label={t('ui.discard')} ask={false} onDelete={() => drafts.drop(d.id)} />
              </span>
            </TableCell>
          )}
        </TableRow>
      ))
  return (
    <>
      <Table className="rows">
        <TableHeader>
          <TableRow>
            {cols.map((c, i) => (
              <TableHead key={i} scope="col" className={c.num ? 'text-right' : undefined}>
                {c.hidden ? <span className="sr-only">{c.head}</span> : c.head}
              </TableHead>
            ))}
            {props.del && (
              <TableHead scope="col">
                <span className="sr-only">{t('ui.actions')}</span>
              </TableHead>
            )}
          </TableRow>
        </TableHeader>
        <TableBody>
          {draftRows(true)}
          {ordered.map((r) => (
            <TableRow key={r.id} className={props.rowClass?.(r)} style={{ viewTransitionName: 'row-' + resource + '-' + r.id }}>
              {tds(r, ctxOf(r))}
              {props.del && (
                <TableCell className="row-actions">
                  <Delete label={t('ui.delete') + ': ' + props.del(r).name} {...props.del(r)} onDelete={() => act(write('DELETE', '/' + resource + '/' + r.id))} />
                </TableCell>
              )}
            </TableRow>
          ))}
          {draftRows(false)}
        </TableBody>
      </Table>
      {drafts && props.addLabel && (
        <Button type="button" variant="ghost" className="mt-1 w-full justify-start text-muted-foreground" onClick={() => drafts.add()}>
          <Plus />
          {props.addLabel}
        </Button>
      )}
    </>
  )
}

/** A select of household members (display names); an old free-text name still shows. */
export function PersonSelect({ value, people, onChange }: { value: string; people: string[]; onChange: (v: string | null) => void }) {
  const { t } = useTr()
  return (
    <Select value={value || EMPTY} onValueChange={(v) => onChange(v === EMPTY ? null : v)}>
      <SelectTrigger size="sm" aria-label={t('balance.person')}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        <SelectItem value={EMPTY}>—</SelectItem>
        {people.map((p) => (
          <SelectItem key={p} value={p}>
            {p}
          </SelectItem>
        ))}
        {value && !people.includes(value) && <SelectItem value={value}>{value}</SelectItem>}
      </SelectContent>
    </Select>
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
