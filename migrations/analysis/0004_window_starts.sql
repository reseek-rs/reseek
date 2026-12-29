-- reports are read back as the API writes them, which names where each window starts by its unit
UPDATE reports SET report = json_set(report, '$.windows', json((
  SELECT json_group_array(json_set(json_remove(value, '$.t'),
    '$.startSeconds', json_extract(value, '$.t')) ORDER BY key)
  FROM json_each(report, '$.windows'))))
WHERE json_valid(report) AND json_type(report, '$.windows') = 'array';
