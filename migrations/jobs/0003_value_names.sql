-- endings and schedule names are read back as the API writes them, in one camelCase word
UPDATE jobs SET ending = 'finishedWithFailures' WHERE ending = 'finished_with_failures';
UPDATE schedules SET ending = 'finishedWithFailures' WHERE ending = 'finished_with_failures';

UPDATE jobs SET starter_name = CASE starter_name
  WHEN 'share-rescan' THEN 'shareRescan'
  WHEN 'release-check' THEN 'releaseCheck'
  WHEN 'country-database' THEN 'countryDatabase'
  ELSE starter_name END
WHERE starter = 'schedule';

UPDATE schedules SET name = CASE name
  WHEN 'share-rescan' THEN 'shareRescan'
  WHEN 'release-check' THEN 'releaseCheck'
  WHEN 'country-database' THEN 'countryDatabase'
  ELSE name END;
