{ Asks nothing and answers p_i = i + 1 (and p_n = 1) in one line of up to 600 KB: wrong, and the interactor stops reading at the first wrong value. }
program bigwrong;
var
  n, i: longint;
begin
  readln(n);
  write('!');
  for i := 1 to n do
    write(' ', i mod n + 1);
  writeln;
  flush(output);
end.
