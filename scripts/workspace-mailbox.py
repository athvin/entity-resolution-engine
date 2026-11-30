"""Return the Directory user ID and alias membership needed by workspace-mail."""

import json
import os
import sys
from urllib.error import HTTPError
from urllib.parse import quote, urlencode
from urllib.request import Request, urlopen


def main():
    query = json.load(sys.stdin)
    primary = query["primary"]
    token = os.environ.get("GOOGLEWORKSPACE_ACCESS_TOKEN")
    if not token:
        sys.exit("Set GOOGLEWORKSPACE_ACCESS_TOKEN to a short-lived Directory admin token.")

    fields = urlencode({"fields": "id,primaryEmail,aliases,isMailboxSetup,suspended,archived"})
    url = f"https://admin.googleapis.com/admin/directory/v1/users/{quote(primary, safe='')}?{fields}"
    request = Request(url, headers={"Authorization": f"Bearer {token}"})
    try:
        with urlopen(request, timeout=15) as response:
            user = json.load(response)
    except HTTPError as error:
        sys.exit(f"Workspace lookup for {primary} returned HTTP {error.code}.")

    if user["primaryEmail"].casefold() != primary.casefold():
        sys.exit(f"{primary} must be a primary Workspace address.")
    if user.get("suspended") or user.get("archived") or not user.get("isMailboxSetup"):
        sys.exit(f"{primary} needs an active Gmail mailbox.")

    aliases = {alias.casefold() for alias in user.get("aliases", [])}
    result = {"id": user["id"], "alias_present": str(query["alias"].casefold() in aliases).lower()}
    json.dump(result, sys.stdout)


if __name__ == "__main__":
    main()
