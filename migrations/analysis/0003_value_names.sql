-- reports are read back as the API writes them, which names each verdict, flag and guide line in
-- one camelCase word; a value that is none of the old names stays
UPDATE reports SET verdict = CASE verdict
  WHEN 'likely_transcode' THEN 'likelyTranscode'
  WHEN 'mixed_sources' THEN 'mixedSources'
  WHEN 'possibly_lossy' THEN 'possiblyLossy'
  ELSE verdict END;

UPDATE reports SET report = json_set(report, '$.verdict',
  CASE json_extract(report, '$.verdict')
    WHEN 'likely_transcode' THEN 'likelyTranscode'
    WHEN 'mixed_sources' THEN 'mixedSources'
    WHEN 'possibly_lossy' THEN 'possiblyLossy'
    ELSE json_extract(report, '$.verdict') END)
WHERE json_valid(report) AND json_type(report, '$.verdict') = 'text';

UPDATE reports SET report = json_set(report, '$.flags', json((
  SELECT json_group_array(CASE value
    WHEN 'bit_padded' THEN 'bitPadded'
    WHEN 'dual_mono' THEN 'dualMono'
    ELSE value END ORDER BY key)
  FROM json_each(report, '$.flags'))))
WHERE json_valid(report) AND json_type(report, '$.flags') = 'array';

UPDATE reports SET report = json_set(report, '$.spectrogram.guides', json((
  SELECT json_group_array(json_set(value, '$.kind',
    CASE json_extract(value, '$.kind')
      WHEN 'file_limit' THEN 'fileLimit'
      ELSE json_extract(value, '$.kind') END) ORDER BY key)
  FROM json_each(report, '$.spectrogram.guides'))))
WHERE json_valid(report) AND json_type(report, '$.spectrogram.guides') = 'array';
