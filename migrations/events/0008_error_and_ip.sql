-- event data is read back as the API writes it, which names what ended a disconnect its error
-- and the address an agent connected from its ip
UPDATE Events SET Data = json_set(json_remove(Data, '$.exception'),
  '$.error', json_extract(Data, '$.exception'))
WHERE Type = 'soulseekClientDisconnected' AND json_valid(Data)
  AND json_type(Data, '$.exception') IS NOT NULL;

UPDATE Events SET Data = json_set(json_remove(Data, '$.ipAddress'),
  '$.ip', json_extract(Data, '$.ipAddress'))
WHERE Type = 'relayAgentConnected' AND json_valid(Data)
  AND json_type(Data, '$.ipAddress') IS NOT NULL;
