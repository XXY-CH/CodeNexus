"""Run a PostgreSQL backup client without placing the database password in argv."""

import os
import re
import sys
from urllib.parse import unquote


def connection(uri):
    # Keep multi-host lists, IPv6, Unix sockets, and escaped options in libpq's
    # own syntax. URI query options override credentials in the authority.
    match = re.fullmatch(r"(postgres(?:ql)?://)([^/?]*)([^?]*)(?:\?(.*))?", uri)
    if not match:
        raise ValueError
    scheme, authority, path, query = match.groups()
    credentials = {}
    info, sep, hosts = authority.rpartition("@")
    if sep:
        user, colon, password = info.partition(":")
        credentials["PGUSER"] = unquote(user, errors="strict")
        if colon:
            credentials["PGPASSWORD"] = unquote(password, errors="strict")
    options = []
    for option in query.split("&") if query else ():
        key, _, value = option.partition("=")
        key = unquote(key, errors="strict")
        if key in ("user", "password"):
            credentials["PG" + key.upper()] = unquote(value, errors="strict")
        elif key == "sslpassword":
            raise ValueError
        else:
            options.append(option)
    suffix = "?" + "&".join(options) if options else ""
    return scheme + hosts + path + suffix, credentials


def main():
    variable, client, *args = sys.argv[1:]
    try:
        uri, credentials = connection(os.environ[variable])
        env = {
            key: value for key, value in os.environ.items()
            if not (key.startswith("CODENEXUS_") and key.endswith("DATABASE_URL"))
        }
        env.update(credentials)
        os.execvpe(client, [client, "--no-password", "--dbname=" + uri, *args], env)
    except (KeyError, ValueError, OSError):
        sys.exit(f"Unable to start {client}. Check the client installation and {variable} PostgreSQL URI.")


if __name__ == "__main__":
    main()
