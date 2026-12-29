-- a message in event data is read back as the API writes it, which names its time sentAt
UPDATE Events SET Data = json_set(json_remove(Data, '$.message.timestamp'),
  '$.message.sentAt', json_extract(Data, '$.message.timestamp'))
WHERE json_valid(Data) AND json_type(Data, '$.message') = 'object'
  AND json_type(Data, '$.message.timestamp') IS NOT NULL;
