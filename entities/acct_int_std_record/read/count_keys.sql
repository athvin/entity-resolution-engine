SELECT count(*) AS n
FROM lake.main.acct_int_std_records AT (VERSION => $snapshot)
WHERE record_key IN (SELECT unnest(string_split($keys, chr(31))))
