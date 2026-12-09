import { useSuspenseQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { act, list, view, write } from '../api'
import { addMonths, thisMonth, useTr } from '../i18n'
import { Check, cx, Icon, Meter, useFilters, useTitle } from '../ui'
import { ListsTable } from './shopping'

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
const icon = (kind: string) => ({ income: 'in', fixed: 'repeat', card: 'card' })[kind] ?? 'bill'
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
      ['home.flow_cards', 'cards', ov.out.cards],
      ['home.flow_bills', 'bills', ov.out.bills],
      ['home.flow_fixed', 'fixed', ov.out.fixed],
      ['home.flow_spend', 'spend', ov.out.spend],
      ['home.flow_savings', 'savings', ov.out.savings],
      ...(ov.spare > 0 ? [['home.flow_spare', 'spare', ov.spare]] : []),
    ] as [string, string, number][]
  ).map(([key, cls, value]) => ({ key, cls, value, width: (value / base) * 100, share: ov.income.money_in > 0 ? value / ov.income.money_in : 0 }))
  const tallest = Math.max(0.01, ...ov.history.flatMap((h) => [h.money_in, h.money_out]))
  const height = (v: number) => ((v / tallest) * 100).toFixed(1) + '%'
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
            <Link to="/" search={{ month: addMonths(ov.month, -1) }} aria-label={t('home.prev')}>
              <Icon name="left" />
            </Link>
            <span>{tr.month(ov.month)}</span>
            <Link to="/" search={{ month: addMonths(ov.month, 1) }} aria-label={t('home.next')}>
              <Icon name="right" />
            </Link>
          </nav>
          <dl className="figures">
            <div>
              <dt>{t('home.money_in')}</dt>
              <dd className="in">{money(ov.income.money_in)}</dd>
            </div>
            <div>
              <dt>{t('home.received')}</dt>
              <dd>{money(ov.income.received)}</dd>
            </div>
            <div>
              <dt>{t('home.money_out')}</dt>
              <dd className="out">{money(ov.out.total)}</dd>
            </div>
            <div>
              <dt>{t('home.left_to_pay')}</dt>
              <dd>{money(Math.max(ov.out.total - ov.paid_out, 0))}</dd>
            </div>
          </dl>
        </div>
      </section>

      <section className="block">
        <section className="pane" aria-labelledby="flow-title">
          <h2 className="pane-title" id="flow-title">
            {t('home.flow')}
          </h2>
          <div className="flow" role="img" aria-label={t('home.flow')}>
            {flow.map((s) => (
              <span key={s.cls} className={s.cls} style={{ width: s.width.toFixed(2) + '%' }} title={t(s.key) + ': ' + money(s.value)} />
            ))}
          </div>
          <ul className="flow-legend">
            {flow.map((s) => (
              <li key={s.cls}>
                <span className="key">
                  <i className={s.cls} />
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
            <Icon name="cart" />
            {t('home.market')}
          </span>
          <span className="value">{missing}</span>
          <span className="sub">
            {t('home.items_missing')} · {t('home.lists_open')} {lists.length}
          </span>
        </Link>
        <Link className="stat" to="/cards">
          <span className="label">
            <Icon name="card" />
            {t('home.cards')}
          </span>
          <span className="value">{money(ov.out.cards)}</span>
          <span className="sub">
            {ov.cards.length} {t('home.cards_n')}
          </span>
        </Link>
        <Link className="stat" to="/transactions" search={{ status: 'bill', month: ov.month }}>
          <span className="label">
            <Icon name="bill" />
            {t('home.bills')}
          </span>
          <span className="value">{money(due('bill'))}</span>
          <span className={cx('sub', late > 0 && 'late')}>
            {late > 0 ? (
              <>
                <Icon name="alert" />
                {t('home.late_n')} {late}
              </>
            ) : (
              t('home.to_pay')
            )}
          </span>
        </Link>
        <Link className="stat" to="/fixed" search={{ month: ov.month }}>
          <span className="label">
            <Icon name="repeat" />
            {t('home.fixed')}
          </span>
          <span className="value">{money(due('fixed'))}</span>
          <span className="sub">
            {count('fixed', 'paid')} {t('home.of')} {count('fixed')} {t('home.paid_n')}
          </span>
        </Link>
      </nav>

      <section className="block">
        <div className="panes two">
          <section className="pane" aria-labelledby="hist-title">
            <h2 className="pane-title" id="hist-title">
              {t('home.history')}
            </h2>
            <p className="chart-legend">
              <span>
                <i className="in" />
                {t('home.in')}
              </span>
              <span>
                <i className="out" />
                {t('home.out')}
              </span>
            </p>
            <div className="history" role="img" aria-label={t('home.history')}>
              {ov.history.map((h, i) => (
                <div key={h.month} className={cx('h-col', i === ov.history.length - 1 && 'now')}>
                  <div className="pair">
                    <span className="in" style={{ height: height(h.money_in) }} title={h.month + ' · ' + t('home.in') + ' ' + money(h.money_in)} />
                    <span
                      className={cx('out', h.money_out > h.money_in && 'over')}
                      style={{ height: height(h.money_out) }}
                      title={h.month + ' · ' + t('home.out') + ' ' + money(h.money_out)}
                    />
                  </div>
                  <span className="m">{tr.month(h.month).slice(0, 3)}</span>
                </div>
              ))}
            </div>
          </section>

          <section className="pane" aria-labelledby="cat-title">
            <h2 className="pane-title" id="cat-title">
              {t('home.by_category')}
            </h2>
            {report.by_category.length === 0 ? (
              <p className="dim empty">└ {t('home.no_expenses')}</p>
            ) : (
              <ul className="bars">
                {report.by_category.map((c) => (
                  <li key={c.category} title={c.category + ': ' + money(c.total)}>
                    <span className="name">{c.category === '-' ? t('home.no_category') : c.category}</span>
                    <span className="bar" aria-hidden="true">
                      <span style={{ width: ((c.total / report.total) * 100).toFixed(1) + '%' }} />
                    </span>
                    <span className="num">{money(c.total)}</span>
                  </li>
                ))}
              </ul>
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
                <table className="agenda">
                  <tbody>
                    {ov.agenda.map((d) => (
                      <tr key={d.kind + d.id} className={cx(d.status, done(d) && 'done')}>
                        <td className="day">{String(d.day).padStart(2, '0')}</td>
                        <th scope="row">
                          <span className="what">
                            <Icon name={icon(d.kind)} />
                            {d.name}
                          </span>
                        </th>
                        <td className={cx('num', d.kind === 'income' && 'in')}>
                          {d.kind === 'income' && '+ '}
                          {money(d.amount)}
                        </td>
                        <td className="check-cell">
                          <Check checked={done(d)} label={d.name + ': ' + t('status.' + d.status)} onToggle={() => act(pay(d, ov.month))} />
                        </td>
                        <td className="state">
                          {d.status === 'late' ? <Icon name="alert" /> : done(d) && <Icon name="check" />}
                          {t('status.' + d.status)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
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
                          <Meter pct={pct} title={money(c.used) + ' / ' + money(c.limit)} />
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
                          <Icon name="pot" /> {p.name}
                        </strong>
                        <span className="bill">{money(p.balance)}</span>
                      </p>
                      {p.target !== null && (
                        <>
                          <Meter pct={pct} className="save" />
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

      <section className="block">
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
