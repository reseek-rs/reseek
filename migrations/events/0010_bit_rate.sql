-- event data is read back as the API writes it, which names an analysis's claimed bit rate as a
-- file's
UPDATE Events SET Data = json_set(json_remove(Data, '$.claimed.bitrateKbps'),
  '$.claimed.bitRate', json_extract(Data, '$.claimed.bitrateKbps'))
WHERE Type = 'fileAnalysisComplete' AND json_valid(Data)
  AND json_type(Data, '$.claimed.bitrateKbps') IS NOT NULL;
