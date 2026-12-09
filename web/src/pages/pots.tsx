import { useSuspenseQuery } from '@tanstack/react-query'
import { act, ApiError, list, showError, write } from '../api'
import { amount } from '../fields'
import { useTr } from '../i18n'
import { Crumbs, Delete, Field, Icon, Meter, sum, Totals, useTitle } from '../ui'

/** Piggy banks: balances, goals, money in and out, and the moves. */
export function Pots() {
  const tr = useTr()
  const { t, money } = tr
  useTitle(t('pots.title'))
  const pots = useSuspenseQuery(list('pots')).data.data
  const moves = useSuspenseQuery(list('transactions', { type: 'saving' })).data.data
  const total = sum(pots, (p) => p.balance)

  const move = (id: number) => async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const form = e.currentTarget
    const value = amount(String(new FormData(form).get('amount')))
    if (!value) return showError(t('ui.invalid'))
    const out = (e.nativeEvent as SubmitEvent).submitter?.getAttribute('name') === 'out'
    try {
      await write('POST', '/pots/' + id + '/move', { amount: out ? -value : value })
      form.reset()
    } catch (err) {
      showError(err instanceof ApiError && err.status === 409 ? t('pots.not_enough') : (err as Error).message)
    }
  }
  const create = async (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault()
    const form = e.currentTarget
    const data = new FormData(form)
    const target = String(data.get('target')).trim()
    const value = target ? amount(target) : undefined
    if (target && value === undefined) return showError(t('ui.invalid'))
    await write('POST', '/pots', { name: String(data.get('name')).trim(), target: value })
    form.reset()
  }

  return (
    <>
      <section className="hero split">
        <div>
          <Crumbs current={t('pots.title')} />
          <h1 className="display">{t('pots.title')}</h1>
          <p className="lead">{t('pots.lead')}</p>
        </div>
        <Totals items={[[t('pots.total'), money(total), total < 0 ? 'warn' : 'ok']]} />
      </section>
      <section className="block">
        <div className="panes two">
          {pots.map((p) => {
            const ctx = { save: (patch: Record<string, unknown>) => write('PATCH', '/pots/' + p.id, patch), draft: false }
            const pct = p.target > 0 ? Math.min(Math.max(p.balance / p.target, 0), 1) : 0
            return (
              <section key={p.id} className="pane pot-card" aria-label={p.name}>
                <h2 className="pane-title">
                  <Icon name="pot" /> <Field row={p} field="name" ctx={ctx} label={t('pots.name')} placeholder={t('pots.name')} />
                </h2>
                <p className="pot-balance">{money(p.balance)}</p>
                {p.target !== null && (
                  <>
                    <Meter pct={pct} className="save" title={tr.percent(pct)} />
                    <p className="pot-line dim">
                      <span>{tr.percent(pct)}</span>
                      <span>
                        {t('pots.missing')} {money(Math.max(p.target - p.balance, 0))}
                      </span>
                    </p>
                  </>
                )}
                <p className="pot-line dim">
                  <span>
                    {t('pots.goal')}: <Field row={p} field="target" ctx={ctx} label={t('pots.goal')} />
                  </span>
                  <span>
                    {t('pots.until')}: <Field row={p} field="target_date" ctx={ctx} label={t('pots.until')} />
                  </span>
                </p>
                <div className="pot-actions">
                  <form onSubmit={(e) => act(move(p.id)(e))}>
                    <input name="amount" inputMode="decimal" placeholder={money(0)} aria-label={t('pots.amount')} required />
                    <button className="primary">
                      <Icon name="plus" />
                      {t('pots.put')}
                    </button>
                    <button name="out" value="true">
                      {t('pots.take')}
                    </button>
                  </form>
                  <Delete label={t('ui.delete') + ': ' + p.name} confirm={t('pots.confirm_delete')} onDelete={() => act(write('DELETE', '/pots/' + p.id))} />
                </div>
              </section>
            )
          })}
          <section className="pane" aria-labelledby="new-pot">
            <h2 className="pane-title" id="new-pot">
              {t('pots.new')}
            </h2>
            <form className="pot-new" onSubmit={(e) => act(create(e))}>
              <input name="name" placeholder={t('pots.name_hint')} aria-label={t('pots.name')} required />
              <input name="target" inputMode="decimal" placeholder={t('pots.goal') + ' (' + money(0) + ')'} aria-label={t('pots.goal')} />
              <button className="primary">
                <Icon name="plus" />
                {t('ui.new')}
              </button>
            </form>
          </section>
        </div>
      </section>
      {moves.length > 0 && (
        <section className="block">
          <section className="pane" aria-labelledby="moves-title">
            <h2 className="pane-title" id="moves-title">
              {t('pots.moves')}
            </h2>
            <div className="table-wrap">
              <table className="agenda moves">
                <thead>
                  <tr>
                    <th scope="col" className="day">
                      {t('pots.date')}
                    </th>
                    <th scope="col">{t('pots.pot')}</th>
                    <th scope="col" className="num">
                      {t('pots.amount')}
                    </th>
                    <th scope="col">
                      <span className="sr-only">{t('ui.actions')}</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {moves.map((m) => (
                    <tr key={m.id}>
                      <td className="day">{tr.date(m.date)}</td>
                      <th scope="row">
                        {m.pot}
                        <span className="move-date">{tr.date(m.date)}</span>
                      </th>
                      <td className="num">{m.amount < 0 ? '− ' + money(-m.amount) : '+ ' + money(m.amount)}</td>
                      <td className="row-actions">
                        <Delete label={t('pots.undo_move') + ': ' + (m.pot ?? '') + ' ' + money(Math.abs(m.amount))} onDelete={() => act(write('DELETE', '/transactions/' + m.id))} />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </section>
        </section>
      )}
    </>
  )
}
