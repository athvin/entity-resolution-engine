SELECT count(*) AS n
FROM lake.main.int_std_records AT (VERSION => $snapshot)
WHERE record_key IN (SELECT unnest(string_split($keys, chr(31))))
