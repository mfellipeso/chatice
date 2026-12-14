import assert from 'node:assert/strict'
import { test } from 'node:test'
import { chips, filters, maskDate, isNewCategory, localDate, maskMoney, parseField, pasteMoney, picked, saveText, scoped, toggle } from './fields.ts'

test('amounts typed either way', () => {
  assert.equal(parseField('amount', '12,90'), 12.9)
  assert.equal(parseField('price', 'R$ 1.234,50'), 1234.5)
  assert.equal(parseField('amount', '1,234.50'), 1234.5)
  assert.equal(parseField('amount', '1.234'), 1234, 'a lone dot before three digits groups thousands')
  assert.equal(parseField('amount', '3.5'), 3.5)
  assert.equal(parseField('amount', '-3'), undefined)
  assert.equal(parseField('amount', 'abc'), undefined)
})

test('whole numbers, days, text and blanks', () => {
  assert.equal(parseField('installments', '10x'), 10)
  assert.equal(parseField('due_day', '1.5'), undefined)
  assert.equal(parseField('date', '06/12/2026'), '2026-12-06')
  assert.equal(parseField('date', '2026-02-30'), undefined)
  assert.equal(parseField('description', '  Pharmacy '), 'Pharmacy')
  assert.equal(parseField('amount', '  '), null)
})

test('a day as a local date (the calendar works in local time)', () => {
  const d = localDate('2026-12-05')!
  assert.deepEqual([d.getFullYear(), d.getMonth(), d.getDate()], [2026, 11, 5])
  assert.equal(localDate('2026-02-31'), undefined)
  assert.equal(localDate(null), undefined)
})

test('money is formatted as it is typed, from the cents up', () => {
  assert.equal(maskMoney('1', 'pt-BR'), '0,01')
  assert.equal(maskMoney('0,012', 'pt-BR'), '0,12')
  assert.equal(maskMoney('0,123', 'pt-BR'), '1,23')
  assert.equal(maskMoney('1,2345', 'pt-BR'), '123,45')
  assert.equal(maskMoney('123,456', 'pt-BR'), '1.234,56')
  assert.equal(maskMoney('1.234,5', 'pt-BR'), '123,45', 'backspace drops the last digit')
  assert.equal(maskMoney('1,234.567', 'en'), '12,345.67')
  assert.equal(maskMoney('R$ abc', 'pt-BR'), '')
  assert.equal(maskMoney('', 'pt-BR'), '')
  assert.equal(parseField('amount', maskMoney('123,456', 'pt-BR')), 1234.56)
})

test('the filters kept in the URL', () => {
  assert.deepEqual(filters({ month: '2026-12', q: '', status: 'bill', category: 'food', person: 'Ana', other: 'x', 'deposits.q': 'gift', 'x.other': 'y' }), {
    month: '2026-12',
    status: 'bill',
    category: 'food',
    person: 'Ana',
    'deposits.q': 'gift',
  })
})

test('a filter with several values', () => {
  assert.deepEqual(picked(undefined), [])
  assert.deepEqual(picked('food, home'), ['food', 'home'])
  assert.equal(toggle(undefined, 'food'), 'food')
  assert.equal(toggle('food', 'home'), 'food,home')
  assert.equal(toggle('food,home', 'food'), 'home')
  assert.equal(toggle('food', 'food'), undefined)
})

test("a pane keeps its own filters; the month is the page's", () => {
  const f = filters({ month: '2026-12', q: 'rent', person: 'Ana', 'deposits.person': 'Bob' })
  assert.deepEqual(scoped(f), f)
  assert.deepEqual(scoped(f, 'deposits'), { month: '2026-12', q: undefined, status: undefined, category: undefined, person: 'Bob' })
})

test('chips: "all" clears the others, another chip leaves "all"', () => {
  const ALL = '-'
  assert.equal(chips(undefined, [ALL, 'bill'], ALL), 'bill')
  assert.equal(chips('bill', ['bill', 'income'], ALL), 'bill,income')
  assert.equal(chips('bill', ['bill', ALL], ALL), undefined)
  assert.equal(chips('bill', [], ALL), undefined)
})

test('a pasted amount keeps its value', () => {
  assert.equal(pasteMoney('50', 'pt-BR'), '50,00')
  assert.equal(pasteMoney('R$ 12.5', 'pt-BR'), '12,50')
  assert.equal(pasteMoney('1.234,5', 'pt-BR'), '1.234,50')
  assert.equal(pasteMoney('abc', 'pt-BR'), '')
})

test('a new category is typed, unused and without commas', () => {
  assert.equal(isNewCategory(' Bars ', ['food']), true)
  assert.equal(isNewCategory('FOOD', ['food']), false)
  assert.equal(isNewCategory('  ', ['food']), false)
  assert.equal(isNewCategory('bars, food', []), false)
})

test('a cell save reports its error instead of throwing', async () => {
  assert.equal(await saveText('a', 'a', () => assert.fail('unchanged text is not saved')), '')
  assert.equal(await saveText('b', 'a', async () => {}), '')
  assert.equal(
    await saveText('b', 'a', () => {
      throw new Error('invalid')
    }),
    'invalid',
  )
  assert.equal(await saveText('b', 'a', () => Promise.reject(new Error('refused'))), 'refused')
})

test('dates are formatted as they are typed', () => {
  assert.equal(maskDate('1', 'pt-BR'), '1')
  assert.equal(maskDate('14', 'pt-BR'), '14')
  assert.equal(maskDate('141', 'pt-BR'), '14/1')
  assert.equal(maskDate('14/122', 'pt-BR'), '14/12/2')
  assert.equal(maskDate('14122026', 'pt-BR'), '14/12/2026')
  assert.equal(maskDate('14/12/20261', 'pt-BR'), '14/12/2026', 'no more than a day')
  assert.equal(maskDate('14/12/', 'pt-BR'), '14/12', 'backspace over a slash removes it')
  assert.equal(maskDate('202612', 'en'), '2026-12')
  assert.equal(maskDate('20261214', 'en'), '2026-12-14')
  assert.equal(maskDate('', 'pt-BR'), '')
  assert.equal(parseField('date', maskDate('14122026', 'pt-BR')), '2026-12-14')
})

test('a pasted date in either form is shown the local way', () => {
  assert.equal(maskDate('2026-12-14', 'pt-BR', true), '14/12/2026')
  assert.equal(maskDate('14/12/2026', 'en', true), '2026-12-14')
  assert.equal(maskDate('14122026', 'pt-BR', true), '14/12/2026')
})
