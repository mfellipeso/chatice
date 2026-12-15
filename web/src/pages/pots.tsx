import { useSuspenseQuery } from '@tanstack/react-query'
import { act, list, showError, write } from '../api'
import { amount } from '../fields'
import { PiggyBank, Plus } from 'lucide-react'
import { Button } from '../components/ui/button'
import { Input } from '../components/ui/input'
import { Progress } from '../components/ui/progress'
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '../components/ui/table'
import { useTitle, useTr } from '../i18n'
import { Crumbs, Delete, Field, RowHead, sum, Totals } from '../ui'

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
      showError(err, { 409: t('pots.not_enough') })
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
      <section className="hero totals-hero">
        <div>
          <Crumbs current={t('pots.title')} />
          <h1 className="display">{t('pots.title')}</h1>
          <p className="lead">{t('pots.lead')}</p>
        </div>
        <Totals items={[[t('pots.total'), money(total), total < 0 ? 'warn' : 'ok']]} />
      </section>
      <section className="page-block">
        <div className="panes two">
          {pots.map((p) => {
            const ctx = { save: (patch: Record<string, unknown>) => write('PATCH', '/pots/' + p.id, patch), draft: false }
            const pct = p.target > 0 ? Math.min(Math.max(p.balance / p.target, 0), 1) : 0
            return (
              <section key={p.id} className="pane pot-card" aria-label={p.name}>
                <h2 className="pane-title">
                  <PiggyBank /> <Field row={p} field="name" ctx={ctx} label={t('pots.name')} placeholder={t('pots.name')} />
                </h2>
                <p className="pot-balance">{money(p.balance)}</p>
                {p.target !== null && (
                  <>
                    <Progress value={pct * 100} className="**:data-[slot=progress-indicator]:bg-chart-5" />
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
                  <form className="flex flex-wrap items-center gap-2" onSubmit={(e) => act(move(p.id)(e))}>
                    <Input name="amount" inputMode="decimal" placeholder={money(0)} aria-label={t('pots.amount')} required className="w-34" />
                    <Button type="submit">
                      <Plus />
                      {t('pots.put')}
                    </Button>
                    <Button type="submit" variant="outline" name="out" value="true">
                      {t('pots.take')}
                    </Button>
                  </form>
                  <Delete label={t('ui.delete') + ': ' + p.name} name={p.name} detail={t('pots.confirm_delete')} onDelete={() => act(write('DELETE', '/pots/' + p.id))} />
                </div>
              </section>
            )
          })}
          <section className="pane" aria-labelledby="new-pot">
            <h2 className="pane-title" id="new-pot">
              {t('pots.new')}
            </h2>
            <form className="flex flex-wrap items-center gap-2" onSubmit={(e) => act(create(e))}>
              <Input name="name" placeholder={t('pots.name_hint')} aria-label={t('pots.name')} required className="flex-[1_1_10rem]" />
              <Input name="target" inputMode="decimal" placeholder={t('pots.goal') + ' (' + money(0) + ')'} aria-label={t('pots.goal')} className="flex-[1_1_10rem]" />
              <Button type="submit">
                <Plus />
                {t('ui.new')}
              </Button>
            </form>
          </section>
        </div>
      </section>
      {moves.length > 0 && (
        <section className="page-block">
          <section className="pane" aria-labelledby="moves-title">
            <h2 className="pane-title" id="moves-title">
              {t('pots.moves')}
            </h2>
            <Table className="moves">
              <TableHeader>
                <TableRow>
                  <TableHead scope="col" className="day">
                    {t('pots.date')}
                  </TableHead>
                  <TableHead scope="col">{t('pots.pot')}</TableHead>
                  <TableHead scope="col" className="text-right">
                    {t('pots.amount')}
                  </TableHead>
                  <TableHead scope="col">
                    <span className="sr-only">{t('ui.actions')}</span>
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {moves.map((m) => (
                  <TableRow key={m.id}>
                    <TableCell className="day dim">{tr.date(m.date)}</TableCell>
                    <RowHead className="w-full">
                      {m.pot}
                      <span className="move-date">{tr.date(m.date)}</span>
                    </RowHead>
                    <TableCell className="num">{m.amount < 0 ? '− ' + money(-m.amount) : '+ ' + money(m.amount)}</TableCell>
                    <TableCell className="row-actions">
                      <Delete label={t('pots.undo_move') + ': ' + (m.pot ?? '') + ' ' + money(Math.abs(m.amount))} name={(m.pot ?? '') + ' ' + money(Math.abs(m.amount))} onDelete={() => act(write('DELETE', '/transactions/' + m.id))} />
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </section>
        </section>
      )}
    </>
  )
}
