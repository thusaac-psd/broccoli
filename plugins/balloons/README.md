# balloons: balloon delivery for onsite contests

A runner queue for the balloons an ICPC-style onsite contest hands out. Every
accepted solve owes the team a balloon in the problem's color; runners take
cards from a phone, walk them to the seat the card leads with, and tap
Delivered. The balloon desk sees who is out with what and fixes stuck claims.

User guide: `website/docs/plugins/balloons.md`.

## How it works

- **Balloons are derived, not stored.** The board reads the contest's accepted
  submissions (first accepted per team and problem inside the contest window,
  for enrolled active contestants and problems still in the contest). The plugin
  only stores what runners did (`balloons.balloon`: claimed or delivered, by
  whom, when). A rejudge needs no hook: a stored balloon whose solve no longer
  stands reads as `revoked`, a runner fetches it back, and a waiting one simply
  leaves the queue.
- **First solves** are the earliest accepted per problem, so a rejudge moves the
  star to the next team.
- **Freeze.** `hold_last_minutes` keeps balloons for solves that close to the
  end as `held` until the contest ends, so the room cannot read the frozen
  scoreboard off the balloons. Unset, it is 60 minutes, and 0 on a contest
  shorter than two hours: the ICPC freeze's own default and short-round rule, so
  a contest that set neither holds exactly what its board hides. Held balloons
  are only counted, never listed. Runners never see the scoreboard. Only final
  verdicts earn a balloon.
- **Seats** are the host's `contest_user.room` / `seat`, which the participants
  dialog sets one by one or from a seat-plan CSV. The print plugin reads the
  same columns for its printouts.
- **Paged lists.** `GET board` returns the counts, rooms and what the caller
  should pick up, never a list. Each list is its own paged read: `GET teams`
  (`view=queue|mine`, one row per team) and `GET balloons`
  (`view=out|fetch|delivered`, one row per balloon), both taking `room`, `q`,
  `page` and `per_page` (at most 100) and answering `{data, pagination}`.
  `view=fetch` ignores `room`: a balloon to fetch back may be in any room.
- **Concurrency.** Every move is one conditional write plus a read-back in a
  transaction: two runners tapping Take get one winner, and the loser is told
  who has it.

## Permissions

| Route                                                                                                     | Permission       |
| --------------------------------------------------------------------------------------------------------- | ---------------- |
| `GET board`, `GET teams`, `GET balloons`, `GET summary`, `POST claim/release/deliver/undeliver/retrieved` | `contest:assist` |
| `POST colors`                                                                                             | `contest:manage` |

`contest:assist` works a contest's onsite queues without managing the contest or
reading submissions. Give it to runners through a role.

## Layout

| Path        | What                                                                         |
| ----------- | ---------------------------------------------------------------------------- |
| `src/`      | WASM plugin: board reads, runner moves, colors                               |
| `frontend/` | React UI: the Balloons page (Queue, Mine, Desk, Setup) and its sidebar entry |
| `e2e/`      | Host-side tests against a real server and database                           |

## Build and test

```bash
just build-plugin plugins/balloons --install
just test-plugin plugins/balloons
just test-plugin-e2e balloons
```
