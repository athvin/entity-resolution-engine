SELECT record_key, source_system, source_record_id,
       company_name, company_name_norm, company_variants, domain, domain_norm,
       phone_e164, phone_valid, addr_street, addr_city, addr_region, addr_postal,
       metadata, updated_at_source
FROM lake.main.acct_int_std_records AT (VERSION => $snapshot)
WHERE record_key IN (SELECT unnest(string_split($keys, chr(31))))
ORDER BY record_key
