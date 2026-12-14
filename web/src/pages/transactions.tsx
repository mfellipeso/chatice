import { useSuspenseQuery } from '@tanstack/react-query'
import { act, list, type Row } from '../api'
import { cn } from 'cn'
import { Badge } from '../components/ui/badge'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '../components/ui/select'
import { today, useTitle, useTr } from '../i18n'
import { CategoryField, Check, Crumbs, Field, Rows, sum, Toolbar, Totals, useDrafts, useFilters, type Col, type Ctx } from '../ui'

const TYPES = ['one_off', 'bill', 'fixed', 'card', 'installments', 'income', 'saving']
// One-off, bill and income entries can switch between those three types.
const RETYPABLE = ['one_off', 'bill', 'income']

/** Each type's colour: the chart colours of the home where it has one. */
const TONE: Record<string, string> = {
  one_off: 'text-muted-foreground',
  bill: 'text-warn',
  fixed: 'text-chart-3',
  card: 'text-chart-1',
  installments: 'text-chart-1',
  income: 'text-ok',
  saving: 'text-chart-5',
}

/** The ledger: every entry with its type, filtered by month, text and type. */
export function Transactions() {
  const tr = useTr()
  const { t, money } = tr
  useTitle(t('ledger.title'))
  const f = useFilters()
  const rows = useSuspenseQuery(list('transactions', { month: f.month, search: f.q, type: f.status, category: f.category, person: f.person, sort: 'done,-date,-id' })).data.data
  const drafts = useDrafts()
  const now = today()
  const incoming = (r: Row) => r.type === 'income' || (r.type === 'saving' && r.amount < 0)
  const typeSelect = (r: Row, ctx: Ctx) => (
    <Select value={r.type} onValueChange={(type) => act(ctx.save({ type }))}>
      <SelectTrigger size="sm" className={TONE[r.type]} aria-label={t('ledger.type')}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {RETYPABLE.map((k) => (
          <SelectItem key={k} value={k}>
            {t('type.' + k)}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  )
  const cols: Col[] = [
    {
      head: t('ledger.paid'),
      hidden: true,
      className: 'check-cell',
      cell: (r, ctx) => r.type === 'bill' && !ctx.draft && <Check checked={!!r.paid} label={t('ledger.paid')} onToggle={() => ctx.save({ paid: !r.paid })} />,
    },
    { head: t('ledger.date'), className: 'dim', cell: (r, ctx) => <Field row={r} field="date" ctx={ctx} label={t('ledger.date')} placeholder={ctx.draft ? tr.date(now) : '—'} /> },
    { head: t('ledger.description'), cell: (r, ctx) => <Field row={r} field="description" ctx={ctx} label={t('ledger.description')} placeholder={t('ledger.description')} className="ink" /> },
    {
      head: t('ledger.type'),
      cell: (r, ctx) =>
        RETYPABLE.includes(r.type) ? (
          typeSelect(r, ctx)
        ) : (
          <Badge variant="outline" className={cn('border-current', TONE[r.type])}>
            {t('type.' + r.type)}
            {r.installments > 1 && ' · ' + r.installments + 'x'}
          </Badge>
        ),
    },
    { head: t('ledger.category'), className: 'dim', cell: (r, ctx) => <CategoryField row={r} ctx={ctx} label={t('ledger.category')} /> },
    {
      head: t('ledger.due_date'),
      className: (r) => (r.type === 'bill' && !r.paid && r.due_date && r.due_date < now ? 'warn' : 'dim'),
      cell: (r, ctx) => <Field row={r} field="due_date" ctx={ctx} label={t('ledger.due_date')} />,
    },
    {
      head: t('ledger.amount'),
      num: true,
      className: (r) => (incoming(r) ? 'ok' : undefined),
      cell: (r, ctx) => <Field row={r} field="amount" ctx={ctx} label={t('ledger.amount')} value={r.amount === undefined ? undefined : Math.abs(r.amount)} />,
    },
  ]
  return (
    <>
      <section className="hero totals-hero">
        <div>
          <Crumbs current={t('ledger.title')} />
          <h1 className="display">{t('ledger.title')}</h1>
        </div>
        <Totals
          items={[
            [t('ledger.in'), money(sum(rows.filter(incoming), (r) => Math.abs(r.amount))), 'ok'],
            [t('ledger.out'), money(sum(rows.filter((r) => r.type !== 'income' && r.type !== 'saving'), (r) => r.amount)), 'warn'],
          ]}
        />
      </section>
      <section className="page-block">
        <section className="pane" aria-labelledby="ledger-title">
          <h2 className="pane-title" id="ledger-title">
            {t('ledger.all')} <span className="dim">{rows.length}</span>
          </h2>
          <Toolbar month="" search categories people chips={[{ label: 'type.all' }, ...TYPES.map((k) => ({ value: k, label: 'type.' + k }))]} onNew={drafts.addTop} />
          <Rows
            resource="transactions"
            rows={rows}
            cols={cols}
            rowClass={(r) => (r.type === 'bill' && r.paid ? 'done' : undefined)}
            del={(r) => ({ name: r.description })}
            drafts={drafts}
            create={{ keys: ['description', 'amount'], defaults: { type: f.status && RETYPABLE.includes(f.status) ? f.status : 'one_off' } }}
            addLabel={t('ledger.new')}
          />
          <p className="dim hint">{t('ledger.hint')}</p>
        </section>
      </section>
    </>
  )
}
