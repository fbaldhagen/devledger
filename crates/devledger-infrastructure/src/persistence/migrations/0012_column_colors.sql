-- A board column's colour (ADR 0037): one of a fixed list of names, or NULL
-- for a plain column. The list is the domain's `ColumnColor`; the CHECK is a
-- backstop so a damaged value cannot be stored (reading also refuses one).
ALTER TABLE board_columns ADD COLUMN color TEXT
    CHECK (color IS NULL OR color IN
        ('red', 'orange', 'yellow', 'green', 'teal', 'blue', 'purple', 'pink'));
