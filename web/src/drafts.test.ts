import assert from 'node:assert/strict'
import { test } from 'node:test'
import { draftBody } from './drafts.ts'

test('a draft is ready once its key fields are filled', () => {
  const create = { keys: ['description', 'amount'], defaults: { type: 'one_off' } }
  assert.equal(draftBody(create, { description: 'Gas' }), undefined)
  assert.equal(draftBody(create, { description: '', amount: 5 }), undefined)
  assert.equal(draftBody(create, { description: 'Gas', amount: null }), undefined)
  assert.deepEqual(draftBody(create, { description: 'Gas', amount: 5 }), { type: 'one_off', description: 'Gas', amount: 5 })
})

test('fixed values win, cleared fields are left out', () => {
  const create = { keys: ['name'], extra: { list_id: 3 }, defaults: { qty: '1' } }
  assert.deepEqual(draftBody(create, { name: 'Rice', list_id: 9, qty: null }), { name: 'Rice', list_id: 3 })
})

test('the first key field still missing', async () => {
  const { missing } = await import('./drafts.ts')
  assert.equal(missing({ keys: ['description', 'amount'] }, { description: 'Gas' }), 'amount')
  assert.equal(missing({ keys: ['description', 'amount'] }, { description: 'Gas', amount: 5 }), undefined)
})
