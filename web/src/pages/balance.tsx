import { useQuery, useSuspenseQuery } from '@tanstack/react-query'
import { act, api, list, sessionQuery, view} from '../api'
import { thisMonth, useTitle, useTr } from '../i18n'
import { Check, Crumbs, Field, PersonSelect, Rows, Toolbar, Totals, useDrafts, useFilters, type Col } from '../ui'

type Balance = { money_in: number; to_receive: number; spent: number; balance: number }

/** The month's money in: monthly incomes (checked once received) and one-off deposits. */
export function Balance() {
  const tr = useTr()
  const { t, money } = tr
  useTitle(t('balance.title'))
  const f = useFilters()
  const d = useFilters('deposits')
  const month = f.month ?? thisMonth()
  const balance = useSuspenseQuery(view<Balance>('balance', month)).data
  const incomes = useSuspenseQuery(list('income_sources', { month, search: f.q, person: f.person })).data.data
  const deposits = useSuspenseQuery(list('deposits', { month, search: d.q, person: d.person })).data.data
  const people = useSuspenseQuery({ queryKey: ['people'], queryFn: () => api<string[]>('/people') }).data
  const me = useQuery(sessionQuery).data?.user?.display_name ?? ''
  const newIncome = useDrafts()
  const newDeposit = useDrafts()
  const person: Col = {
    head: t('balance.person'),
    cell: (r, ctx) => <PersonSelect value={r.person ?? ''} people={people} onChange={(v) => act(ctx.save({ person: v }))} />,
  }
  const incomeCols: Col[] = [
    { head: t('balance.name'), cell: (r, ctx) => <Field row={r} field="name" ctx={ctx} label={t('balance.name')} placeholder={t('balance.name')} /> },
    person,
    { head: t('balance.pay_day'), num: true, cell: (r, ctx) => <Field row={r} field="pay_day" ctx={ctx} label={t('balance.pay_day')} /> },
    { head: t('balance.amount'), num: true, cell: (r, ctx) => <Field row={r} field="amount" ctx={ctx} label={t('balance.amount')} /> },
    {
      head: t('balance.this_month'),
      className: 'check-cell',
      cell: (r, ctx) =>
        !ctx.draft && (
          <Check
            checked={!!r.paid}
            label={t('balance.paid') + ': ' + r.name}
            onToggle={() => ctx.save({ paid: !r.paid }, { method: 'PUT', path: '/income_sources/' + r.id + '/months/' + month, body: { paid: !r.paid } })}
          />
        ),
    },
  ]
  const depositCols: Col[] = [
    { head: t('balance.description'), cell: (r, ctx) => <Field row={r} field="description" ctx={ctx} label={t('balance.description')} placeholder={t('balance.description')} /> },
    person,
    { head: t('balance.date'), className: 'dim', cell: (r, ctx) => <Field row={r} field="date" ctx={ctx} label={t('balance.date')} placeholder={ctx.draft ? t('cards.today') : '—'} /> },
    { head: t('balance.amount'), num: true, cell: (r, ctx) => <Field row={r} field="amount" ctx={ctx} label={t('balance.amount')} /> },
  ]
  return (
    <>
      <section className="hero totals-hero">
        <div>
          <Crumbs current={t('balance.title')} />
          <h1 className="display">{money(balance.balance)}</h1>
        </div>
        <Totals
          items={[
            [t('balance.received'), money(balance.money_in), 'ok'],
            [t('balance.to_receive'), money(balance.to_receive)],
            [t('balance.spent'), money(balance.spent), 'warn'],
          ]}
        />
      </section>
      <section className="page-block">
        <section className="pane" aria-labelledby="incomes-title">
          <h2 className="pane-title" id="incomes-title">
            {t('balance.incomes')} <span className="dim">{incomes.length}</span>
          </h2>
          <Toolbar month={month} search people onNew={newIncome.addTop} />
          <Rows
            resource="income_sources"
            rows={incomes}
            cols={incomeCols}
            rowClass={(r) => (r.paid ? 'done' : undefined)}
            del={(r) => ({ name: r.name })}
            drafts={newIncome}
            create={{ keys: ['name'], defaults: { person: me } }}
            addLabel={t('balance.new_income')}
          />
        </section>
      </section>
      <section className="page-block">
        <section className="pane" aria-labelledby="deposits-title">
          <h2 className="pane-title" id="deposits-title">
            {t('balance.deposits')} · {tr.month(month)} <span className="dim">{deposits.length}</span>
          </h2>
          <Toolbar search people scope="deposits" onNew={newDeposit.addTop} />
          <Rows
            resource="deposits"
            rows={deposits}
            cols={depositCols}
            del={(r) => ({ name: r.description })}
            drafts={newDeposit}
            create={{ keys: ['description', 'amount'], defaults: { person: me } }}
            addLabel={t('balance.new_deposit')}
          />
        </section>
      </section>
    </>
  )
}
