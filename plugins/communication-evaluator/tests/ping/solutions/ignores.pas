{ Answers the first number wrongly, then ignores the jury's -1 and keeps answering. }
program ignores;
var
  k, x: int64;
begin
  readln(k);
  readln(x);
  writeln(x);
  flush(output);
  while true do
  begin
    writeln(1);
    flush(output);
  end;
end.
