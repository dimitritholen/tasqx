import { ApiError } from '../api/envelope';
import { initialState } from './initialState';
import { lostWrite } from './lostWrites';
import { failedFiles, importCounts, plainPath, refreshCounts, refreshedOne, whySkipped } from './memoryFiles';

describe('the words for docs and their files', () => {
  it('shows a path without the prefix Windows has for a long one', () => {
    expect(plainPath('\\\\?\\C:\\notes\\a.md')).toBe('C:\\notes\\a.md');
    expect(plainPath('\\\\?\\UNC\\server\\share\\a.md')).toBe('\\\\server\\share\\a.md');
    expect(plainPath('/notes/a.md')).toBe('/notes/a.md');
  });

  it('counts each file of an import once', () => {
    const result = { imported: 3, replaced: 0, unchanged: 0, docs: [], replaced_docs: [] };
    expect(importCounts(result)).toBe('3 added, 0 changed, 0 skipped');
    expect(whySkipped(result)).toBeNull();
    const linked = { ...result, aliases_skipped: [{ source: 'a.md', via: ['b.md', 'c.md'] }] };
    expect(importCounts(linked)).toBe('3 added, 0 changed, 2 skipped');
    expect(whySkipped(linked)).toBe('Skipped: 2 are links to a file that was read.');
  });

  it('speaks of files that are not found only when there are any', () => {
    expect(refreshCounts({ checked: 2, refreshed: [], missing: [], unchanged: 2, rekeyed: [], rekey_blocked: [] })).toBe('0 changed, 2 the same, of 2 from a file.');
  });

  it('says of one doc that its source changed, or why it did not', () => {
    const same = { checked: 1, refreshed: [], missing: [], unchanged: 1, rekeyed: [], rekey_blocked: [] };
    const move = [{ id: 'd1', from: '/notes/a.md', to: 'site/a.md' }];
    expect(refreshedOne({ ...same, rekeyed: move })).toMatch(/^The file did not change.* Its source is site\/a.md now\.$/);
    expect(refreshedOne({ ...same, rekey_blocked: move })).toMatch(/ Its source stays \/notes\/a.md, because another document has site\/a.md\.$/);
  });

  it('finds no failed files in an error that names none', () => {
    expect(failedFiles(null)).toEqual([]);
    expect(failedFiles(new ApiError('bad_request', 'no'))).toEqual([]);
  });

  it('names an import and a refresh that got no answer, and the doc when it was of one', () => {
    const state = initialState();
    expect(lostWrite(state, 'memory.import', { path: '/notes' })).toEqual({ key: 'memory.import', what: 'an import into memory' });
    expect(lostWrite(state, 'memory.refresh', {})).toEqual({ key: 'memory.refresh', what: 'a refresh of memory from its files' });
    expect(lostWrite(state, 'memory.refresh', { id: 'd1' })).toEqual({ key: 'd1', what: 'a change to a memory document' });
  });
});
