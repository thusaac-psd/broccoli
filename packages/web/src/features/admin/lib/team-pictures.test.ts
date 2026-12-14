import assert from 'node:assert/strict';
import { test } from 'node:test';

import { fileStem, matchPictures, type PictureTeam } from './team-pictures.ts';

const teams: PictureTeam[] = [
  {
    user_id: 1,
    username: 'thu_1',
    display_name: 'Tsinghua One',
    organization: 'Tsinghua University',
    short_name: 'THU-1',
  },
  {
    user_id: 2,
    username: 'thu_2',
    display_name: 'Tsinghua Two',
    organization: 'Tsinghua University',
  },
  {
    user_id: 3,
    username: 'pku_1',
    display_name: 'Same Name',
    organization: '北京大学',
  },
  { user_id: 4, username: 'pku_2', display_name: 'Same Name' },
];

const files = (...names: string[]) => names.map((name) => ({ name }));

test('a file name loses its folders and last extension', () => {
  assert.equal(
    fileStem('logos/Tsinghua University.png'),
    'Tsinghua University',
  );
  assert.equal(fileStem('C:\\photos\\thu_1.final.jpg'), 'thu_1.final');
  assert.equal(fileStem('.hidden'), '.hidden');
});

test('a logo named after a school goes to every team of it', () => {
  const [thu, pku] = matchPictures(
    files('tsinghua  university.PNG', '北京大学.svg'),
    'logo',
    teams,
  );
  assert.deepEqual(thu?.target, { by: 'school', name: 'Tsinghua University' });
  assert.deepEqual(thu && 'userIds' in thu ? thu.userIds : null, [1, 2]);
  assert.deepEqual(pku && 'userIds' in pku ? pku.userIds : null, [3]);
});

test('a photo is named after one team: username, short name, display name', () => {
  const matches = matchPictures(
    files('THU_2.jpg', 'thu-1.jpg', 'Same Name.jpg', 'Tsinghua University.jpg'),
    'photo',
    teams,
  );
  assert.deepEqual(
    matches.map((m) => (m.target ? m.userIds : m.reason)),
    [[2], [1], 'noMatch', 'noMatch'],
  );
});

test('a second file for the same team is a duplicate, not a replacement', () => {
  const matches = matchPictures(
    files('Tsinghua University.png', 'thu_1.png', 'nobody.png'),
    'logo',
    teams,
  );
  assert.deepEqual(
    matches.map((m) => (m.target ? m.userIds : m.reason)),
    [[1, 2], 'duplicate', 'noMatch'],
  );
});
