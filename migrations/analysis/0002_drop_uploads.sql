-- files are no longer uploaded for analysis, and a report under the temporary root names a root
-- that no longer reads
DELETE FROM reports WHERE root = 'temporary';
