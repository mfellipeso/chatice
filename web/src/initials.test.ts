import assert from 'node:assert/strict'
import { test } from 'node:test'
import { initials } from './initials.ts'

test('initials of the first and last names', () => {
  assert.equal(initials('Ana Souza'), 'AS')
  assert.equal(initials('  bruno de lima  '), 'BL')
  assert.equal(initials('Ana'), 'A')
  assert.equal(initials('Érica'), 'É')
  assert.equal(initials(''), '?')
})
