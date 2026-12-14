import { useSuspenseQuery } from '@tanstack/react-query'
import { Link, useNavigate, useParams } from '@tanstack/react-router'
import { act, list, write, type Row } from '../api'
import { cn } from 'cn'
import { Check as CheckIcon, PanelRight } from 'lucide-react'
import { Button } from '../components/ui/button'
import { useTitle, useTr } from '../i18n'
import { Check, Crumbs, Delete, Field, OpenButton, Rows, Toolbar, Totals, useDrafts, useFilters, type Col } from '../ui'

/** Shopping lists, open first: done check, date, name (with "open"), progress and total. */
export function ListsTable({ lists }: { lists: Row[] }) {
  const tr = useTr()
  const { t } = tr
  if (lists.length === 0) return <p className="dim empty">└ {t('shopping.none')}</p>
  const cols: Col[] = [
    {
      head: t('shopping.done'),
      hidden: true,
      className: 'check-cell',
      cell: (l, ctx) => <Check checked={l.done} label={t('shopping.done') + ': ' + (l.name ?? '')} onToggle={() => ctx.save({ done: !l.done })} />,
    },
    { head: t('shopping.date'), cell: (l) => <span className="ink">{tr.date(l.date)}</span> },
    {
      head: t('shopping.name'),
      rowHeader: true,
      cell: (l, ctx) => (
        <span className="name-cell">
          <Field row={l} field="name" ctx={ctx} label={t('shopping.name')} placeholder={t('shopping.untitled')} className="ink" />
          <OpenButton>
            <Link to="/shopping/$id" params={{ id: String(l.id) }}>
              <PanelRight />
              {t('ui.open')}
            </Link>
          </OpenButton>
        </span>
      ),
    },
    {
      head: t('shopping.progress'),
      num: true,
      cell: (l) => (
        <span className="ink">
          {l.bought}/{l.items}
        </span>
      ),
    },
    { head: t('shopping.total'), num: true, cell: (l) => <span className="ink">{tr.money(l.total)}</span> },
  ]
  return <Rows resource="shopping_lists" rows={lists} cols={cols} rowClass={(l) => (l.done ? 'done' : undefined)} />
}

// Open and done together is every list, as is neither.
const done = (status?: string) => (status === 'open' ? false : status === 'done' ? true : undefined)

export function Shopping() {
  const { t } = useTr()
  useTitle(t('shopping.title'))
  const f = useFilters()
  const navigate = useNavigate()
  const lists = useSuspenseQuery(list('shopping_lists', { month: f.month, search: f.q, done: done(f.status) })).data.data
  const start = async () => {
    const { data } = await write('POST', '/shopping_lists', {})
    await navigate({ to: '/shopping/$id', params: { id: String(data.id) } })
  }
  return (
    <>
      <section className="hero">
        <Crumbs current={t('shopping.eyebrow')} />
        <h1 className="display">{t('shopping.title')}</h1>
      </section>
      <section className="page-block">
        <section className="pane" aria-labelledby="lists-title">
          <h2 className="pane-title" id="lists-title">
            {t('shopping.all')} <span className="dim">{lists.length}</span>
          </h2>
          <Toolbar
            month={f.month ?? ''}
            search
            chips={[
              { label: 'shopping.filter_all' },
              { value: 'open', label: 'shopping.open' },
              { value: 'done', label: 'shopping.done' },
            ]}
            onNew={() => act(start())}
          />
          <ListsTable lists={lists} />
        </section>
      </section>
    </>
  )
}

/** One list: its name, date and finish button, and its items. */
export function ShoppingList() {
  const tr = useTr()
  const { t } = tr
  const id = Number(useParams({ strict: false }).id)
  const f = useFilters()
  const navigate = useNavigate()
  const l = useSuspenseQuery(list('shopping_lists', { id })).data.data[0]
  const items = useSuspenseQuery(list('shopping_items', { list_id: id, status: f.status, search: f.q })).data.data
  const drafts = useDrafts()
  useTitle(l?.name || t('shopping.untitled'))
  if (!l) return <p className="dim empty">└ 404</p>
  const save = (patch: Row) => write('PATCH', '/shopping_lists/' + id, patch)
  const ctx = { save, draft: false }
  const cols: Col[] = [
    {
      head: t('shopping.bought'),
      hidden: true,
      className: 'check-cell',
      cell: (i, c) => {
        const bought = i.status === 'bought'
        return <Check checked={bought} label={t('shopping.bought') + ': ' + (i.item ?? '')} onToggle={() => c.save({ status: bought ? 'pending' : 'bought' })} />
      },
    },
    { head: t('shopping.item'), cell: (i, c) => <Field row={i} field="item" ctx={c} label={t('shopping.item')} placeholder={t('shopping.item')} className="ink" /> },
    { head: t('shopping.qty'), className: 'dim', cell: (i, c) => <Field row={i} field="qty" ctx={c} label={t('shopping.qty')} /> },
    { head: t('shopping.price'), num: true, cell: (i, c) => <Field row={i} field="price" ctx={c} label={t('shopping.price')} /> },
  ]
  return (
    <>
      <section className="hero totals-hero">
        <div>
          <Crumbs parent={<Link to="/shopping">{t('shopping.title')}</Link>} current={tr.date(l.date)} />
          <h1 className={cn('display', l.done && 'struck')}>
            <Field row={l} field="name" ctx={ctx} label={t('shopping.name')} placeholder={t('shopping.untitled')} />
          </h1>
          <div className="list-actions">
            <span className="small-link">
              {t('shopping.date')}: <Field row={l} field="date" ctx={ctx} label={t('shopping.date')} />
            </span>
            <Button type="button" size="sm" variant={l.done ? 'outline' : 'default'} onClick={() => act(save({ done: !l.done }))}>
              {l.done ? (
                t('shopping.reopen')
              ) : (
                <>
                  <CheckIcon />
                  {t('shopping.finish')}
                </>
              )}
            </Button>
            <Delete
              label={t('shopping.delete_list')}
              detail={t('shopping.confirm_delete_list')}
              onDelete={() => act(write('DELETE', '/shopping_lists/' + id).then(() => navigate({ to: '/shopping' })))}
            />
          </div>
        </div>
        <Totals
          items={[
            [t('shopping.bought') + ' · ' + l.bought, tr.money(l.total)],
            [t('shopping.pending'), String(l.items - l.bought), 'warn'],
          ]}
        />
      </section>
      <section className="page-block">
        <section className="pane" aria-labelledby="items-title">
          <h2 className="pane-title" id="items-title">
            {t('shopping.items')} <span className="dim">{items.length}</span>
          </h2>
          <Toolbar
            search
            chips={[
              { label: 'shopping.filter_all' },
              { value: 'pending', label: 'shopping.pending' },
              { value: 'bought', label: 'shopping.bought' },
            ]}
            onNew={drafts.addTop}
          />
          <Rows
            resource="shopping_items"
            rows={items}
            cols={cols}
            rowClass={(i) => (i.status === 'bought' ? 'done' : l.done ? 'skipped' : undefined)}
            del={(i) => ({ name: i.item })}
            drafts={drafts}
            create={{ keys: ['item'], extra: { list_id: id } }}
            addLabel={t('shopping.new_item')}
          />
        </section>
      </section>
    </>
  )
}
