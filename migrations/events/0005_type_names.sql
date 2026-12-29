-- an event's type, and the type a script run was for, are read back as the API writes them: the
-- old name with its first letter in lower case
UPDATE Events SET Data = json_set(Data, '$.eventType',
  lower(substr(json_extract(Data, '$.eventType'), 1, 1)) || substr(json_extract(Data, '$.eventType'), 2))
WHERE Type = 'ScriptRunCompleted' AND json_valid(Data) AND json_type(Data, '$.eventType') = 'text'
  AND json_extract(Data, '$.eventType') GLOB '[A-Z]*';

UPDATE Events SET Type = lower(substr(Type, 1, 1)) || substr(Type, 2) WHERE Type GLOB '[A-Z]*';
