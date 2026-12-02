# Ping (fragile manager)

Ping (`../ping/statement.md`) with a jury that trusts its contestant: the
manager keeps `SIGPIPE` and aborts on a read that fails, as a manager that
asserts on its input does. A contestant that fails on its own is judged on its
own failure; the manager's failure counts only when no contestant failed.
