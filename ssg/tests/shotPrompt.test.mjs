import test from 'node:test'
import assert from 'node:assert/strict'
import { newShot, shotPrompt } from '../src/features/creation/video/shotPrompt.ts'

test('shot descriptions become a single prompt with transitions and shared audio', () => {
  const shots = [newShot(' A long shot '), newShot('A hand turns the key!'),
    { text: 'The garden appears.', transition: 'dissolve' }]
  const draft = { shots, sound: 'Music continues.' }
  assert.equal(shotPrompt(draft, text => text),
    'A long shot. The shot cuts to the next view. A hand turns the key! The image dissolves into the next shot. The garden appears. Music continues.')
  assert.equal(shotPrompt({ shots: shots.slice(0, 2), sound: '' }, () => 'Cut.'),
    'A long shot. Cut. A hand turns the key!')
})
