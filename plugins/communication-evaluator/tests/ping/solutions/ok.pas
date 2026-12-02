program ok;
var
  k, i, x: int64;
begin
  readln(k);
  for i := 1 to k do
  begin
    readln(x);
    if x < 0 then halt(0);
    writeln(x + 1);
    flush(output);
  end;
end.
