import { storeNames } from './draftOwner';

/** Stores named beside each other: short, and no two alike (D348, task #254). */
it.each<[string, string[], string[]]>([
  ['one by its folder and file', ['C:\\Users\\me\\tasqx\\tasks.db'], ['tasqx\\tasks.db']],
  ['two with different folders the same way', ['/a/work/tasks.db', '/a/home/tasks.db'], ['work/tasks.db', 'home/tasks.db']],
  ['two that end alike by as much more as tells them apart', ['/m/work/data/tasks.db', '/m/home/data/tasks.db', '/m/x/tasks.db'], ['work/data/tasks.db', 'home/data/tasks.db', 'x/tasks.db']],
  ['one whose whole path is the end of another in full', ['/data/tasks.db', '/srv/data/tasks.db'], ['/data/tasks.db', 'srv/data/tasks.db']],
  ['the same store twice as one', ['/a/work/tasks.db', '/a/work/tasks.db'], ['work/tasks.db', 'work/tasks.db']],
  ['one without a file as it is', ['a store with no file'], ['a store with no file']],
])('names %s', (_what, stores, names) => {
  const named = storeNames(stores);
  expect(stores.map((store) => named.get(store))).toEqual(names);
});
