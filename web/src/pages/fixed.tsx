import { useSuspenseQuery } from '@tanstack/react-query'
import { list} from '../api'
import { thisMonth, useTitle, useTr } from '../i18n'
import { Check, Crumbs, Field, Rows, sum, Toolbar, Totals, useDrafts, useFilters, type Col } from '../ui'

/** Monthly bills paid outside a card, checked month by month. */
export function Fixed() {
  const { t, money } = useTr()
  useTitle(t('fixed.title'))
  const f = useFilters()
  const month = f.month ?? thisMonth()
  const fixed = useSuspenseQuery(list('fixed_bills', { month, search: f.q })).data.data
  const drafts = useDrafts()
  const cols: Col[] = [
    {
      head: t('fixed.paid'),
      hidden: true,
      className: 'check-cell',
      cell: (r, ctx) =>
        !ctx.draft && (
          <Check checked={!!r.paid} label={t('fixed.paid') + ': ' + r.name} onToggle={() => ctx.save({ paid: !r.paid }, { method: 'PUT', path: '/fixed_bills/' + r.id + '/months/' + month, body: { paid: !r.paid } })} />
        ),
    },
    { head: t('fixed.name'), cell: (r, ctx) => <Field row={r} field="name" ctx={ctx} label={t('fixed.name')} placeholder={t('fixed.name')} className="ink" /> },
    { head: t('fixed.method'), className: 'dim', cell: (r, ctx) => <Field row={r} field="method" ctx={ctx} label={t('fixed.method')} placeholder="pix" /> },
    { head: t('fixed.due_day'), num: true, cell: (r, ctx) => <Field row={r} field="due_day" ctx={ctx} label={t('fixed.due_day')} /> },
    { head: t('fixed.amount'), num: true, cell: (r, ctx) => <Field row={r} field="amount" ctx={ctx} label={t('fixed.amount')} /> },
  ]
  return (
    <>
      <section className="hero totals-hero">
        <div>
          <Crumbs current={t('fixed.title')} />
          <h1 className="display">{t('fixed.title')}</h1>
        </div>
        <Totals
          items={[
            [t('fixed.unpaid'), money(sum(fixed.filter((r) => !r.paid), (r) => r.amount ?? 0)), 'warn'],
            [t('fixed.paid'), money(sum(fixed.filter((r) => r.paid), (r) => r.amount ?? 0)), 'ok'],
          ]}
        />
      </section>
      <section className="page-block">
        <section className="pane" aria-labelledby="fixed-title">
          <h2 className="pane-title" id="fixed-title">
            {t('fixed.all')} <span className="dim">{fixed.length}</span>
          </h2>
          <Toolbar month={month} search onNew={drafts.addTop} />
          <Rows
            resource="fixed_bills"
            rows={fixed}
            cols={cols}
            rowClass={(r) => (r.paid ? 'done' : undefined)}
            del={(r) => ({ name: r.name })}
            drafts={drafts}
            create={{ keys: ['name'] }}
            addLabel={t('fixed.new')}
          />
        </section>
      </section>
    </>
  )
}
