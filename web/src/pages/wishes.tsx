import { useSuspenseQuery } from '@tanstack/react-query'
import { list } from '../api'
import { ExternalLink } from 'lucide-react'
import { useTr } from '../i18n'
import { Check, Crumbs, Field, OpenButton, Rows, sum, Toolbar, Totals, useDrafts, useTitle, type Col } from '../ui'

/** Things someone wants to buy. */
export function Wishes() {
  const { t, money } = useTr()
  useTitle(t('wishes.title'))
  const wishes = useSuspenseQuery(list('wishes')).data.data
  const drafts = useDrafts()
  const cols: Col[] = [
    {
      head: t('wishes.bought'),
      hidden: true,
      className: 'check-cell',
      cell: (w, ctx) => !ctx.draft && <Check checked={w.bought} label={t('wishes.bought') + ': ' + w.item} onToggle={() => ctx.save({ bought: !w.bought })} />,
    },
    { head: t('wishes.item'), cell: (w, ctx) => <Field row={w} field="item" ctx={ctx} label={t('wishes.item')} placeholder={t('wishes.item')} className="ink" /> },
    {
      head: t('wishes.link'),
      className: 'dim',
      cell: (w, ctx) => (
        <span className="name-cell">
          <Field row={w} field="link" ctx={ctx} label={t('wishes.link')} placeholder="https://…" className="link-cell" />
          {/^https?:\/\//.test(w.link ?? '') && (
            <OpenButton>
              <a href={w.link} target="_blank" rel="noopener noreferrer">
                <ExternalLink />
                {t('ui.open')}
              </a>
            </OpenButton>
          )}
        </span>
      ),
    },
    { head: t('wishes.price'), num: true, cell: (w, ctx) => <Field row={w} field="price" ctx={ctx} label={t('wishes.price')} /> },
  ]
  return (
    <>
      <section className="hero split">
        <div>
          <Crumbs current={t('wishes.title')} />
          <h1 className="display">{t('wishes.title')}</h1>
        </div>
        <Totals items={[[t('wishes.total'), money(sum(wishes.filter((w) => !w.bought), (w) => w.price ?? 0))]]} />
      </section>
      <section className="page-block">
        <section className="pane" aria-labelledby="wishes-title">
          <h2 className="pane-title" id="wishes-title">
            {t('wishes.all')} <span className="dim">{wishes.length}</span>
          </h2>
          <Toolbar onNew={drafts.addTop} />
          <Rows
            resource="wishes"
            rows={wishes}
            cols={cols}
            rowClass={(w) => (w.bought ? 'done' : undefined)}
            del={(w) => ({ name: w.item })}
            drafts={drafts}
            create={{ keys: ['item'] }}
            addLabel={t('wishes.new')}
          />
        </section>
      </section>
    </>
  )
}
