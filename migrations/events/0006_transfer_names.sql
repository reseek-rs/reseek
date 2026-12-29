-- a transfer in event data is read back as the API writes it, which names why it failed its
-- error and each duration by its unit
UPDATE Events SET Data = json_set(json_remove(Data, '$.transfer.exception'),
  '$.transfer.error', json_extract(Data, '$.transfer.exception'))
WHERE json_valid(Data) AND json_type(Data, '$.transfer') = 'object'
  AND json_type(Data, '$.transfer.exception') IS NOT NULL;

UPDATE Events SET Data = json_set(json_remove(Data, '$.transfer.elapsedTime'),
  '$.transfer.elapsedMs', json_extract(Data, '$.transfer.elapsedTime'))
WHERE json_valid(Data) AND json_type(Data, '$.transfer') = 'object'
  AND json_type(Data, '$.transfer.elapsedTime') IS NOT NULL;

UPDATE Events SET Data = json_set(json_remove(Data, '$.transfer.remainingTime'),
  '$.transfer.remainingMs', json_extract(Data, '$.transfer.remainingTime'))
WHERE json_valid(Data) AND json_type(Data, '$.transfer') = 'object'
  AND json_type(Data, '$.transfer.remainingTime') IS NOT NULL;
