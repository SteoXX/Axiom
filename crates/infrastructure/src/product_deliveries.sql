-- A checkpoint intent shields the original schedule while the source ref
-- moves. Only its immediate acknowledgement makes that shield permanent.
-- Releasing an unperformed move must restore ordinary evidence inspection.
SELECT json_extract(p.state,'$.build.pending.run') AS run_id
FROM products AS p
LEFT JOIN products AS n ON n.project_id=p.project_id AND n.sequence=p.sequence+1
WHERE json_extract(p.state,'$.build.pending.run') IS NOT NULL
  AND (n.sequence IS NULL OR json_extract(n.state,'$.build.checkpoints[#-1].run')=json_extract(p.state,'$.build.pending.run'))
