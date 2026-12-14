import assert from 'node:assert/strict'
import { test } from 'node:test'
import { filters, localDate, maskMoney, parseField, picked, toggle } from './fields.ts'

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
  assert.deepEqual(filters({ month: '2026-12', q: '', status: 'bill', category: 'food', person: 'Ana', other: 'x' }), {
    month: '2026-12',
    q: undefined,
    status: 'bill',
    category: 'food',
    person: 'Ana',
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
