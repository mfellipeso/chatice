import { useSuspenseQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { list, view, write } from '../api'
import { cn } from 'cn'
import { ArrowDownToLine, Check as CheckIcon, ChevronLeft, ChevronRight, CircleAlert, CreditCard, PiggyBank, Receipt, Repeat, ShoppingCart } from 'lucide-react'
import { Bar, BarChart, CartesianGrid, LabelList, XAxis, YAxis } from 'recharts'
import { Button } from '../components/ui/button'
import { ChartContainer, ChartLegend, ChartLegendContent, ChartTooltip, ChartTooltipContent, type ChartConfig } from '../components/ui/chart'
import { Progress } from '../components/ui/progress'
import { Table, TableBody, TableCell, TableRow } from '../components/ui/table'
import { addMonths, thisMonth, useTitle, useTr } from '../i18n'
import { Check, RowHead, useFilters } from '../ui'
import { ListsTable } from './shopping'

const CATEGORY = { total: { color: 'var(--chart-4)' } } satisfies ChartConfig

type Due = { day: number; kind: string; name: string; amount: number; status: string; id: number }
type Overview = {
  month: string
  today: number | null
  income: { money_in: number; received: number }
  out: { cards: number; bills: number; fixed: number; spend: number; savings: number; total: number }
  paid_out: number
  spare: number
  agenda: Due[]
  cards: { id: number; name: string; last4: string | null; closing_day: number | null; due_day: number | null; limit: number | null; bill: number; used: number }[]
  pots: { id: number; name: string; balance: number; target: number | null }[]
  history: { month: string; money_in: number; money_out: number }[]
}
type Report = { total: number; by_category: { category: string; total: number }[] }

const done = (d: Due) => d.status === 'paid' || d.status === 'received'
const ICONS: Record<string, typeof Receipt> = { income: ArrowDownToLine, fixed: Repeat, card: CreditCard }
const icon = (kind: string) => ICONS[kind] ?? Receipt
/** Position of a day on the 1..31 strip, percent. */
const left = (day: number) => (((day - 0.5) / 31) * 100).toFixed(2) + '%'

/** Where an agenda entry's paid (received) check goes. */
function pay(d: Due, month: string) {
  const paid = !done(d)
  switch (d.kind) {
    case 'bill':
      return write('PATCH', '/transactions/' + d.id, { paid })
    case 'fixed':
      return write('PUT', '/fixed_bills/' + d.id + '/months/' + month, { paid })
    case 'card':
      return write('PUT', '/cards/' + d.id + '/months/' + month, { paid })
    default:
      return write('PUT', '/income_sources/' + d.id + '/months/' + month, { paid })
  }
}

export function Home() {
  const tr = useTr()
  const { t, money } = tr
  useTitle()
  const month = useFilters().month ?? thisMonth()
  const ov = useSuspenseQuery(view<Overview>('overview', month)).data
  const report = useSuspenseQuery(view<Report>('report', month)).data
  const lists = useSuspenseQuery(list('shopping_lists', { done: false })).data.data
  const missing = useSuspenseQuery(list('shopping_items', { status: 'pending', per_page: 1 })).data.total

  const base = Math.max(ov.income.money_in, ov.out.total, 0.01)
  const flow = (
    [
      ['home.flow_cards', 'cards', ov.out.cards, 'var(--chart-1)'],
      ['home.flow_bills', 'bills', ov.out.bills, 'var(--chart-2)'],
      ['home.flow_fixed', 'fixed', ov.out.fixed, 'var(--chart-3)'],
      ['home.flow_spend', 'spend', ov.out.spend, 'var(--chart-4)'],
      ['home.flow_savings', 'savings', ov.out.savings, 'var(--chart-5)'],
      ...(ov.spare > 0 ? [['home.flow_spare', 'spare', ov.spare, 'var(--line-strong)']] : []),
    ] as [string, string, number, string][]
  ).map(([key, id, value, color]) => ({ key, id, value, color, share: ov.income.money_in > 0 ? value / ov.income.money_in : 0 }))
  const flowConfig = Object.fromEntries(flow.map((s) => [s.id, { label: t(s.key), color: s.color }])) satisfies ChartConfig
  const histConfig = { money_in: { label: t('home.in'), color: 'var(--c-in)' }, money_out: { label: t('home.out'), color: 'var(--c-out)' } } satisfies ChartConfig
  const history = ov.history.map((h) => ({ ...h, m: tr.shortMonth(h.month) }))
  const categories = report.by_category.map((c) => ({ name: c.category === '-' ? t('home.no_category') : c.category, total: c.total }))
  // A tooltip row: swatch, the series' label (else the bar's own name) and the amount.
  const moneyRow = (config: ChartConfig) => (value: unknown, name: unknown, item: { color?: string; payload?: { name?: string } }) => (
    <>
      <span className="size-2.5 shrink-0 rounded-[2px]" style={{ background: item.color }} />
      <span className="flex-1 text-muted-foreground">{config[String(name)]?.label ?? item.payload?.name ?? String(name)}</span>
      <span className="font-medium tabular-nums">{money(Number(value))}</span>
    </>
  )
  const due = (kind: string) => ov.agenda.filter((d) => d.kind === kind && !done(d)).reduce((s, d) => s + d.amount, 0)
  const count = (kind: string, status?: string) => ov.agenda.filter((d) => d.kind === kind && (!status || d.status === status)).length
  const late = count('bill', 'late')

  return (
    <>
      <section className="hero month-hero">
        <div>
          <p className="eyebrow">
            {tr.month(ov.month)}
            {ov.today && ' · ' + t('home.today_is') + ' ' + ov.today}
          </p>
          <h1 className="display">
            <em className={ov.spare < 0 ? 'short' : undefined}>{money(ov.spare)}</em>
          </h1>
          <p className="lead-serif">{t(ov.spare < 0 ? 'home.short_lead' : 'home.spare_lead')}</p>
        </div>
        <div className="month-side">
          <nav className="month-nav" aria-label={t('home.month')}>
            <Button asChild variant="ghost" size="icon">
              <Link to="/" search={{ month: addMonths(ov.month, -1) }} aria-label={t('home.prev')}>
                <ChevronLeft />
              </Link>
            </Button>
            <span>{tr.month(ov.month)}</span>
            <Button asChild variant="ghost" size="icon">
              <Link to="/" search={{ month: addMonths(ov.month, 1) }} aria-label={t('home.next')}>
                <ChevronRight />
              </Link>
            </Button>
          </nav>
          <dl className="figures">
            <div>
              <dt>{t('home.money_in')}</dt>
              <dd>{money(ov.income.money_in)}</dd>
            </div>
            <div>
              <dt>{t('home.received')}</dt>
              <dd>{money(ov.income.received)}</dd>
            </div>
            <div>
              <dt>{t('home.money_out')}</dt>
              <dd>{money(ov.out.total)}</dd>
            </div>
            <div>
              <dt>{t('home.left_to_pay')}</dt>
              <dd>{money(Math.max(ov.out.total - ov.paid_out, 0))}</dd>
            </div>
          </dl>
        </div>
      </section>

      <section className="page-block">
        <section className="pane" aria-labelledby="flow-title">
          <h2 className="pane-title" id="flow-title">
            {t('home.flow')}
          </h2>
          <ChartContainer config={flowConfig} className="aspect-auto h-7 w-full" role="img" aria-label={t('home.flow')}>
            <BarChart data={[Object.fromEntries(flow.map((s) => [s.id, s.value]))]} layout="vertical" margin={{ top: 0, right: 0, bottom: 0, left: 0 }} barCategoryGap={0}>
              <XAxis type="number" hide domain={[0, base]} />
              <YAxis type="category" hide />
              {/* One bar, one row: shared would list every slice (and the first one only fits). */}
              <ChartTooltip shared={false} cursor={false} content={<ChartTooltipContent hideLabel formatter={moneyRow(flowConfig)} />} />
              {flow.map((s) => {
                // the ends of the bar are its first and last visible slices
                const shown = flow.filter((x) => x.value > 0)
                const start = s === shown[0] ? 2 : 0
                const end = s === shown[shown.length - 1] ? 2 : 0
                return <Bar key={s.id} dataKey={s.id} stackId="flow" fill={'var(--color-' + s.id + ')'} radius={[start, end, end, start]} />
              })}
            </BarChart>
          </ChartContainer>
          <ul className="flow-legend">
            {flow.map((s) => (
              <li key={s.id}>
                <span className="key">
                  <i style={{ background: flowConfig[s.id].color }} />
                  {t(s.key)}
                </span>
                <span className="v">{money(s.value)}</span>
                <span className="dim">
                  {tr.percent(s.share)} {t('home.of_income')}
                </span>
              </li>
            ))}
          </ul>
        </section>
      </section>

      <nav className="stats" aria-label={t('home.panel')}>
        <Link className="stat" to="/shopping">
          <span className="label">
            <ShoppingCart />
            {t('home.market')}
          </span>
          <span className="value">{missing}</span>
          <span className="sub">
            {t('home.items_missing')} · {t('home.lists_open')} {lists.length}
          </span>
        </Link>
        <Link className="stat" to="/cards">
          <span className="label">
            <CreditCard />
            {t('home.cards')}
          </span>
          <span className="value">{money(ov.out.cards)}</span>
          <span className="sub">
            {ov.cards.length} {t('home.cards_n')}
          </span>
        </Link>
        <Link className="stat" to="/transactions" search={{ status: 'bill', month: ov.month }}>
          <span className="label">
            <Receipt />
            {t('home.bills')}
          </span>
          <span className="value">{money(due('bill'))}</span>
          <span className={cn('sub', late > 0 && 'late')}>
            {late > 0 ? (
              <>
                <CircleAlert />
                {t('home.late_n')} {late}
              </>
            ) : (
              t('home.to_pay')
            )}
          </span>
        </Link>
        <Link className="stat" to="/fixed" search={{ month: ov.month }}>
          <span className="label">
            <Repeat />
            {t('home.fixed')}
          </span>
          <span className="value">{money(due('fixed'))}</span>
          <span className="sub">
            {count('fixed', 'paid')} {t('home.of')} {count('fixed')} {t('home.paid_n')}
          </span>
        </Link>
      </nav>

      <section className="page-block">
        <div className="panes two">
          <section className="pane" aria-labelledby="hist-title">
            <h2 className="pane-title" id="hist-title">
              {t('home.history')}
            </h2>
            <ChartContainer config={histConfig} className="aspect-auto h-60 w-full" role="img" aria-label={t('home.history')}>
              <BarChart data={history} margin={{ top: 4, right: 0, bottom: 0, left: 0 }}>
                <CartesianGrid vertical={false} />
                <XAxis dataKey="m" tickLine={false} axisLine={false} tickMargin={8} />
                <ChartTooltip cursor={false} content={<ChartTooltipContent formatter={moneyRow(histConfig)} />} />
                <ChartLegend verticalAlign="top" content={<ChartLegendContent />} />
                <Bar dataKey="money_in" fill="var(--color-money_in)" radius={[4, 4, 0, 0]} />
                <Bar dataKey="money_out" fill="var(--color-money_out)" radius={[4, 4, 0, 0]} />
              </BarChart>
            </ChartContainer>
          </section>

          <section className="pane" aria-labelledby="cat-title">
            <h2 className="pane-title" id="cat-title">
              {t('home.by_category')}
            </h2>
            {report.by_category.length === 0 ? (
              <p className="dim empty">└ {t('home.no_expenses')}</p>
            ) : (
              <ChartContainer config={CATEGORY} className="aspect-auto w-full" style={{ height: categories.length * 36 }} role="img" aria-label={t('home.by_category')}>
                <BarChart data={categories} layout="vertical" margin={{ top: 0, right: 96, bottom: 0, left: 0 }}>
                  <XAxis type="number" hide />
                  <YAxis type="category" dataKey="name" tickLine={false} axisLine={false} width={110} />
                  <ChartTooltip cursor={false} content={<ChartTooltipContent hideLabel formatter={moneyRow(CATEGORY)} />} />
                  <Bar dataKey="total" fill="var(--color-total)" radius={4} barSize={12}>
                    <LabelList dataKey="total" position="right" offset={8} className="fill-foreground tabular-nums" formatter={(v: unknown) => money(Number(v))} />
                  </Bar>
                </BarChart>
              </ChartContainer>
            )}
          </section>

          <section className="pane" aria-labelledby="agenda-title">
            <h2 className="pane-title" id="agenda-title">
              {t('home.agenda')}
            </h2>
            {ov.agenda.length === 0 ? (
              <p className="dim empty">└ {t('home.nothing_due')}</p>
            ) : (
              <>
                <div className="strip" aria-hidden="true">
                  {ov.today && (
                    <>
                      <span className="past" style={{ width: left(ov.today) }} />
                      <span className="today" style={{ left: left(ov.today) }}>
                        {t('home.today')}
                      </span>
                    </>
                  )}
                  {ov.agenda.map((d) => (
                    <span key={d.kind + d.id} className={'dot ' + d.status} style={{ left: left(d.day) }} title={d.day + ' · ' + d.name + ' ' + money(d.amount)} />
                  ))}
                </div>
                <Table className="agenda">
                  <TableBody>
                    {ov.agenda.map((d) => {
                      const Kind = icon(d.kind)
                      return (
                        <TableRow key={d.kind + d.id} className={cn(d.status, done(d) && 'done')}>
                          <TableCell className="day">{String(d.day).padStart(2, '0')}</TableCell>
                          <RowHead className="w-full">
                            <span className="what">
                              <Kind />
                              {d.name}
                            </span>
                          </RowHead>
                          <TableCell className="num">
                            {d.kind === 'income' && '+ '}
                            {money(d.amount)}
                          </TableCell>
                          <TableCell className="check-cell">
                            <Check checked={done(d)} label={d.name + ': ' + t('status.' + d.status)} onToggle={() => pay(d, ov.month)} />
                          </TableCell>
                          <TableCell className="state">
                            {d.status === 'late' ? <CircleAlert /> : done(d) && <CheckIcon />}
                            {t('status.' + d.status)}
                          </TableCell>
                        </TableRow>
                      )
                    })}
                  </TableBody>
                </Table>
              </>
            )}
          </section>

          <section className="pane" aria-labelledby="cards-title">
            <h2 className="pane-title" id="cards-title">
              {t('home.cards')}
            </h2>
            {ov.cards.length === 0 ? (
              <p className="dim empty">└ {t('cards.empty')}</p>
            ) : (
              <ul className="meters">
                {ov.cards.map((c) => {
                  const pct = c.limit && c.limit > 0 ? Math.min(c.used / c.limit, 1) : 0
                  return (
                    <li key={c.id}>
                      <p className="head">
                        <strong>{c.name}</strong>
                        {c.last4 && <span className="dim">•••• {c.last4}</span>}
                        <span className="bill">
                          {t('home.bill')} {money(c.bill)}
                        </span>
                      </p>
                      {c.limit !== null ? (
                        <>
                          <Progress value={pct * 100} title={money(c.used) + ' / ' + money(c.limit)} className="*:bg-chart-1" />
                          <p className="line">
                            <span>
                              {t('home.used')} {money(c.used)} · {tr.percent(pct)} {t('home.of_limit')}
                            </span>
                            {c.due_day && (
                              <span>
                                {t('home.due_day')} {c.due_day}
                              </span>
                            )}
                          </p>
                        </>
                      ) : (
                        <p className="line">
                          <span>
                            {t('home.used')} {money(c.used)}
                          </span>
                          {c.closing_day && (
                            <span>
                              {t('home.closes')} {c.closing_day}
                            </span>
                          )}
                        </p>
                      )}
                    </li>
                  )
                })}
              </ul>
            )}
          </section>

          <section className="pane pot" aria-labelledby="pot-title">
            <h2 className="pane-title" id="pot-title">
              <Link to="/pots">{t('pots.title')} →</Link>
            </h2>
            {ov.pots.length === 0 ? (
              <p className="dim empty">
                └ {t('pots.empty')} <Link to="/pots">{t('pots.create')} →</Link>
              </p>
            ) : (
              <ul className="meters">
                {ov.pots.map((p) => {
                  const pct = p.target && p.target > 0 ? Math.min(Math.max(p.balance / p.target, 0), 1) : 0
                  return (
                    <li key={p.id}>
                      <p className="head">
                        <strong>
                          <PiggyBank /> {p.name}
                        </strong>
                        <span className="bill">{money(p.balance)}</span>
                      </p>
                      {p.target !== null && (
                        <>
                          <Progress value={pct * 100} className="*:bg-chart-5" />
                          <p className="line">
                            <span>
                              {tr.percent(pct)} {t('pots.of_goal')} {money(p.target)}
                            </span>
                          </p>
                        </>
                      )}
                    </li>
                  )
                })}
              </ul>
            )}
          </section>
        </div>
      </section>

      <section className="page-block">
        <p className="section-head">
          <span>{t('home.shopping')}</span>
          <Link to="/shopping">{t('shopping.see_all')} →</Link>
        </p>
        <section className="pane" aria-labelledby="open-title">
          <h2 className="pane-title" id="open-title">
            {t('shopping.open_lists')} <span className="dim">{lists.length}</span>
          </h2>
          <ListsTable lists={lists} />
        </section>
      </section>
    </>
  )
}
