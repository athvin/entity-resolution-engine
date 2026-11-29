SELECT count(*) AS n,
       count(company_name) AS c_company_name,
       count(domain) AS c_domain,
       count(phone_e164) AS c_phone_e164,
       count(addr_street) AS c_addr_street,
       count(addr_city) AS c_addr_city,
       count(addr_region) AS c_addr_region,
       count(addr_postal) AS c_addr_postal
FROM lake.main.acct_golden_records AT (VERSION => $snapshot)
