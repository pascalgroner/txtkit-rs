# Security

Please report vulnerabilities privately through GitHub's "Report a vulnerability" button (Security tab of the
repository), not as a public issue. You will get an answer within a few days.

What the app does on your system: it reads and writes the files you open, keeps backups of unsaved documents as plain
text in its settings folder, and contacts the network only when you press "Check new Version" in the About dialog
(HTTPS download of one small JSON file with the system `curl`). It sends no data about you.
