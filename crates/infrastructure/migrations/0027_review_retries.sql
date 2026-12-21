-- Prior inputs lack retry provenance. Leave these unknown on upgrade.
ALTER TABLE run_inputs ADD COLUMN review_retry INTEGER CHECK(review_retry IN (0,1));
