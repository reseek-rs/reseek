-- a file's attributes are read back as the API writes them, which names each attribute type in
-- one camelCase word; a type that is none of the old names, a number among them, stays
UPDATE files SET attributeJson = (
  SELECT json_group_array(json_set(value, '$.type', CASE json_extract(value, '$.type')
    WHEN 'BitRate' THEN 'bitRate'
    WHEN 'Length' THEN 'length'
    WHEN 'VariableBitRate' THEN 'variableBitRate'
    WHEN 'SampleRate' THEN 'sampleRate'
    WHEN 'BitDepth' THEN 'bitDepth'
    ELSE json_extract(value, '$.type') END) ORDER BY key)
  FROM json_each(files.attributeJson))
WHERE json_valid(attributeJson) AND json_type(attributeJson) = 'array'
  AND attributeJson GLOB '*"type":"[A-Z]*';
