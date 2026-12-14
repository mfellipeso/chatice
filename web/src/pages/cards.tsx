import { useSuspenseQuery } from '@tanstack/react-query'
import { Link, useNavigate, useParams } from '@tanstack/react-router'
import { act, list, write, type Row } from '../api'
import { PanelRight } from 'lucide-react'
import { useTitle, useTr } from '../i18n'
import { Crumbs, Delete, Field, OpenButton, Rows, Toolbar, Totals, useDrafts, useFilters, type Col } from '../ui'

export function Cards() {
  const tr = useTr()
  const { t, money } = tr
  useTitle(t('cards.title'))
  const f = useFilters()
  const cards = useSuspenseQuery(list('cards', { search: f.q })).data.data
  const drafts = useDrafts()
  const cols: Col[] = [
    {
      head: t('cards.name'),
      rowHeader: true,
      cell: (k, ctx) => (
        <span className="name-cell">
          <Field row={k} field="name" ctx={ctx} label={t('cards.name')} placeholder={t('cards.name')} />
          {!ctx.draft && (
            <OpenButton>
              <Link to="/cards/$id" params={{ id: String(k.id) }}>
                <PanelRight />
                {t('ui.open')}
              </Link>
            </OpenButton>
          )}
        </span>
      ),
    },
    { head: t('cards.last4'), className: 'dim', cell: (k, ctx) => <Field row={k} field="last4" ctx={ctx} label={t('cards.last4')} placeholder="····" /> },
    { head: t('cards.closing_day'), num: true, cell: (k, ctx) => <Field row={k} field="closing_day" ctx={ctx} label={t('cards.closing_day')} /> },
    { head: t('cards.due_day'), num: true, cell: (k, ctx) => <Field row={k} field="due_day" ctx={ctx} label={t('cards.due_day')} /> },
    { head: t('cards.limit'), num: true, cell: (k, ctx) => <Field row={k} field="credit_limit" ctx={ctx} label={t('cards.limit')} /> },
    { head: t('cards.bill'), num: true, cell: (k, ctx) => (ctx.draft ? <span className="dim">—</span> : money(k.bill)) },
    {
      head: t('cards.available'),
      num: true,
      cell: (k, ctx) => (ctx.draft || k.available === null ? <span className="dim">—</span> : money(k.available)),
    },
  ]
  return (
    <>
      <section className="hero">
        <Crumbs current={t('cards.title')} />
        <h1 className="display">{t('cards.title')}</h1>
      </section>
      <section className="page-block">
        <section className="pane" aria-labelledby="cards-title">
          <h2 className="pane-title" id="cards-title">
            {t('cards.all')} <span className="dim">{cards.length}</span>
          </h2>
          <Toolbar search onNew={drafts.addTop} />
          <Rows
            resource="cards"
            rows={cards}
            cols={cols}
            del={(k) => ({ name: k.name, detail: t('cards.confirm_delete') })}
            drafts={drafts}
            create={{ keys: ['name'] }}
            addLabel={t('cards.new_card')}
          />
        </section>
      </section>
    </>
  )
}

/** Which installment the current bill holds. */
function installment(c: Row, tr: ReturnType<typeof useTr>) {
  if (c.installment > c.installments) return tr.t('cards.paid_off')
  if (c.installment === 0) return tr.t('cards.next_bill')
  if (c.installment < 0) return tr.t('cards.first_bill') + ': ' + tr.month(c.first_bill)
  return c.installment + '/' + c.installments + ' · ' + tr.money(c.installment_amount)
}

/** One card: its bill and limit, and its charges. */
export function Card() {
  const tr = useTr()
  const { t, money } = tr
  const id = Number(useParams({ strict: false }).id)
  const f = useFilters()
  const navigate = useNavigate()
  const card = useSuspenseQuery(list('cards', { id })).data.data[0]
  const charges = useSuspenseQuery(list('card_charges', { card_id: id, month: f.month, search: f.q, category: f.category })).data.data
  const drafts = useDrafts()
  useTitle(card?.name)
  if (!card) return <p className="dim empty">└ 404</p>
  const ctx = { save: (patch: Row) => write('PATCH', '/cards/' + id, patch), draft: false }
  const cols: Col[] = [
    { head: t('cards.description'), cell: (c, x) => <Field row={c} field="description" ctx={x} label={t('cards.description')} placeholder={t('cards.description')} className="ink" /> },
    { head: t('cards.date'), className: 'dim', cell: (c, x) => <Field row={c} field="date" ctx={x} label={t('cards.date')} placeholder={x.draft ? t('cards.today') : '—'} /> },
    { head: t('cards.amount'), num: true, cell: (c, x) => <Field row={c} field="amount" ctx={x} label={t('cards.amount')} /> },
    { head: t('cards.installments'), num: true, cell: (c, x) => <Field row={c} field="installments" ctx={x} label={t('cards.installments')} placeholder="1" /> },
    { head: t('cards.installment'), num: true, className: 'dim', cell: (c, x) => (x.draft ? '—' : installment(c, tr)) },
  ]
  const facts = [
    card.closing_day && t('cards.closing_day') + ' ' + card.closing_day,
    card.due_day && t('cards.due_day') + ' ' + card.due_day,
    card.credit_limit !== null && t('cards.limit') + ' ' + money(card.credit_limit),
  ].filter(Boolean)
  return (
    <>
      <section className="hero totals-hero">
        <div>
          <Crumbs parent={<Link to="/cards">{t('cards.title')}</Link>} current={card.last4 ? '•••• ' + card.last4 : card.name} />
          <h1 className="display">
            <Field row={card} field="name" ctx={ctx} label={t('cards.name')} placeholder={t('cards.name')} />
          </h1>
          <div className="list-actions">
            <span className="small-link">{facts.join(' · ')}</span>
            <Delete
              label={t('cards.delete_card')}
              detail={t('cards.confirm_delete')}
              onDelete={() => act(write('DELETE', '/cards/' + id).then(() => navigate({ to: '/cards' })))}
            />
          </div>
        </div>
        <Totals
          items={[
            [t('cards.bill'), money(card.bill)],
            [t('cards.used'), money(card.used)],
            ...(card.available !== null ? [[t('cards.available'), money(card.available), card.available < 0 ? 'warn' : 'ok'] as [string, string, string]] : []),
          ]}
        />
      </section>
      <section className="page-block">
        <section className="pane" aria-labelledby="charges-title">
          <h2 className="pane-title" id="charges-title">
            {t('cards.charges')} <span className="dim">{charges.length}</span>
          </h2>
          <Toolbar month="" search categories onNew={drafts.addTop} />
          <Rows
            resource="card_charges"
            rows={charges}
            cols={cols}
            rowClass={(c) => (c.installment > c.installments ? 'done' : undefined)}
            del={(c) => ({ name: c.description })}
            drafts={drafts}
            create={{ keys: ['description', 'amount'], extra: { card_id: id } }}
            addLabel={t('cards.new_charge')}
          />
        </section>
      </section>
    </>
  )
}
