program binary;
var
  t, game: longint;
  n, lo, hi, mid: int64;
  reply: string;
begin
  readln(t);
  for game := 1 to t do
  begin
    readln(n);
    lo := 1;
    hi := n;
    while lo < hi do
    begin
      mid := (lo + hi + 1) div 2;
      writeln('? ', mid);
      flush(output);
      readln(reply);
      if reply = '-1' then halt(0);
      if reply = '>=' then lo := mid else hi := mid - 1;
    end;
    writeln('! ', lo);
    flush(output);
    readln(reply);
    if reply <> '1' then halt(0);
  end;
end.
