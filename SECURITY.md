# Security

Please report vulnerabilities privately through GitHub's "Report a vulnerability"
(Security tab of this repository) rather than in a public issue. Include the command or IDE
action, the project layout that triggers it, what happened and what you expected. We aim to
reply within a week.

In scope: anything that makes the `baic` CLI or the VS Code or JetBrains plugin run code from
the project it scans, write outside its output folder and the `.gitignore` update it makes, or
send project contents off the machine.

Out of scope: content the user chooses to share after an export, and issues in third-party
dependencies that have no path through this project (report those upstream).
