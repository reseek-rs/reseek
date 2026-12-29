-- event data is read back as the API writes it, which names what ended a disconnect in
-- camelCase. a kind no list of the daemon's holds reads as another error of the client
UPDATE Events SET Data = json_set(Data, '$.error.type',
  CASE json_extract(Data, '$.error.type')
    WHEN 'IntentionalDisconnect' THEN 'intentional'
    WHEN 'ApplicationShutdown' THEN 'shutdown'
    WHEN 'Relogin' THEN 'relogin'
    WHEN 'InvalidArgument' THEN 'invalidArgument'
    WHEN 'InvalidOperation' THEN 'invalidOperation'
    WHEN 'Timeout' THEN 'timeout'
    WHEN 'Cancelled' THEN 'canceled'
    WHEN 'Address' THEN 'address'
    WHEN 'Listen' THEN 'listen'
    WHEN 'LoginRejected' THEN 'loginRejected'
    WHEN 'LoginNoResponse' THEN 'loginNoResponse'
    WHEN 'KickedFromServer' THEN 'kicked'
    WHEN 'Connection' THEN 'connection'
    WHEN 'Message' THEN 'message'
    WHEN 'Disposed' THEN 'clientShutdown'
    ELSE 'client'
  END)
WHERE Type = 'soulseekClientDisconnected' AND json_valid(Data)
  AND json_type(Data, '$.error.type') = 'text';
