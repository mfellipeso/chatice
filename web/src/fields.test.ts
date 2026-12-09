import assert from 'node:assert/strict'
import { test } from 'node:test'
import { localDate, parseField } from './fields.ts'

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
