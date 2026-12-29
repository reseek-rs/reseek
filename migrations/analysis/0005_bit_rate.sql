-- reports are read back as the API writes them, which names the claimed bit rate as a file's
UPDATE reports SET report = json_set(json_remove(report, '$.claimed.bitrateKbps'),
  '$.claimed.bitRate', json_extract(report, '$.claimed.bitrateKbps'))
WHERE json_valid(report) AND json_type(report, '$.claimed.bitrateKbps') IS NOT NULL;
