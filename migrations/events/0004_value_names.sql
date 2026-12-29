-- event data is read back as the API writes it, which names each role, job ending, schedule and
-- analysis reading in one camelCase word; a value that is none of the old names stays
UPDATE Events SET Data = json_set(Data, '$.role', CASE json_extract(Data, '$.role')
    WHEN 'ReadOnly' THEN 'readOnly'
    WHEN 'ReadWrite' THEN 'readWrite'
    WHEN 'Administrator' THEN 'administrator'
    ELSE json_extract(Data, '$.role') END)
WHERE Type IN ('TokenCreated', 'TokenRevoked', 'SessionCreated') AND json_valid(Data)
  AND json_type(Data, '$.role') = 'text';

UPDATE Events SET Data = json_set(Data, '$.ending', 'finishedWithFailures')
WHERE Type = 'JobFinished' AND json_valid(Data)
  AND json_extract(Data, '$.ending') = 'finished_with_failures';

UPDATE Events SET Data = json_set(Data, '$.starter.name', CASE json_extract(Data, '$.starter.name')
    WHEN 'share-rescan' THEN 'shareRescan'
    WHEN 'release-check' THEN 'releaseCheck'
    WHEN 'country-database' THEN 'countryDatabase'
    ELSE json_extract(Data, '$.starter.name') END)
WHERE Type = 'JobFinished' AND json_valid(Data)
  AND json_extract(Data, '$.starter.kind') = 'schedule'
  AND json_type(Data, '$.starter.name') = 'text';

UPDATE Events SET Data = json_set(Data, '$.verdict',
  CASE json_extract(Data, '$.verdict')
    WHEN 'likely_transcode' THEN 'likelyTranscode'
    WHEN 'mixed_sources' THEN 'mixedSources'
    WHEN 'possibly_lossy' THEN 'possiblyLossy'
    ELSE json_extract(Data, '$.verdict') END)
WHERE Type = 'FileAnalysisComplete' AND json_valid(Data)
  AND json_type(Data, '$.verdict') = 'text';

UPDATE Events SET Data = json_set(Data, '$.flags', json((
  SELECT json_group_array(CASE value
    WHEN 'bit_padded' THEN 'bitPadded'
    WHEN 'dual_mono' THEN 'dualMono'
    ELSE value END ORDER BY key)
  FROM json_each(Data, '$.flags'))))
WHERE Type = 'FileAnalysisComplete' AND json_valid(Data)
  AND json_type(Data, '$.flags') = 'array';

UPDATE Events SET Data = json_set(Data, '$.spectrogram.guides', json((
  SELECT json_group_array(json_set(value, '$.kind',
    CASE json_extract(value, '$.kind')
      WHEN 'file_limit' THEN 'fileLimit'
      ELSE json_extract(value, '$.kind') END) ORDER BY key)
  FROM json_each(Data, '$.spectrogram.guides'))))
WHERE Type = 'FileAnalysisComplete' AND json_valid(Data)
  AND json_type(Data, '$.spectrogram.guides') = 'array';
