-- event data is read back as the API writes it, which names each state, direction and presence
-- in one camelCase word; a value that is none of the old names stays
UPDATE Events SET Data = json_set(Data,
  '$.transfer.state', CASE json_extract(Data, '$.transfer.state')
    WHEN 'Requested' THEN 'requested'
    WHEN 'Queued, Locally' THEN 'queuedLocally'
    WHEN 'Queued, Remotely' THEN 'queuedRemotely'
    WHEN 'Initializing' THEN 'initializing'
    WHEN 'InProgress' THEN 'inProgress'
    WHEN 'Completed, Succeeded' THEN 'succeeded'
    WHEN 'Completed, Cancelled' THEN 'canceled'
    WHEN 'Completed, TimedOut' THEN 'timedOut'
    WHEN 'Completed, Errored' THEN 'errored'
    WHEN 'Completed, Rejected' THEN 'rejected'
    WHEN 'Completed, Aborted' THEN 'aborted'
    ELSE json_extract(Data, '$.transfer.state') END,
  '$.transfer.direction', CASE json_extract(Data, '$.transfer.direction')
    WHEN 'Download' THEN 'download'
    WHEN 'Upload' THEN 'upload'
    ELSE json_extract(Data, '$.transfer.direction') END)
WHERE json_valid(Data) AND json_type(Data, '$.transfer') = 'object';

UPDATE Events SET Data = json_set(Data, '$.message.direction',
  CASE json_extract(Data, '$.message.direction')
    WHEN 'In' THEN 'in'
    WHEN 'Out' THEN 'out'
    ELSE json_extract(Data, '$.message.direction') END)
WHERE json_valid(Data) AND json_type(Data, '$.message.direction') = 'text';

UPDATE Events SET Data = json_set(Data,
  '$.presence', lower(json_extract(Data, '$.presence')),
  '$.previous', lower(json_extract(Data, '$.previous')))
WHERE Type = 'BuddyPresenceChanged' AND json_valid(Data)
  AND json_extract(Data, '$.presence') IN ('Online', 'Away', 'Offline')
  AND json_extract(Data, '$.previous') IN ('Online', 'Away', 'Offline');
