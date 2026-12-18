"""Export the expense journal."""


def export_csv(rows, category=None):
    raise NotImplementedError


if __name__ == '__main__':
    print(export_csv([dict(date='2026-01-01', category='Travel', note='Bus', cents=250)]), end='')
