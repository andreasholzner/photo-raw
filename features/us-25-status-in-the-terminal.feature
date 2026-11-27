Feature: US-25 — Status in the terminal
  As the owner, I get a list of all folders with open steps in the terminal, also without
  darktable running.

  `photoflow status` reads darktable's library — only reads it, also while darktable is open — and
  lists every folder with open steps; `photoflow status --all` also names the folders that are
  done and those the tool has never processed. A photo counts as processed once the tool has
  given it a class, an open step or a report. Folders below my photo root are shown by their
  name there.

  Rule: The status lists the folders with open steps

    Scenario: Open, done and not processed folders
      Given darktable's library holds these photos:
        | folder                  | photo | tags                                                      |
        | 2024-03-02 Dividalen    | 1     | photoflow\|class\|day, photoflow\|open\|check exposure     |
        | 2024-03-02 Dividalen    | 2     | photoflow\|open\|day or night?                             |
        | 2024-03-02 Dividalen    | 3     | photoflow\|open\|day or night?                             |
        | 2024-07-13 Lofoten      | 4     | photoflow\|class\|day                                      |
        | 2024-07-13 Lofoten      | 5     |                                                           |
        | 2025-07-22 Stetind      | 6     | photoflow\|class\|day, Reise\|Stetind                      |
        | 2019 Norwegen           | 7     | Reise\|Norwegen                                            |
      When I run "photoflow status --all"
      Then it prints:
        """
        Open steps:
          2024-03-02 Dividalen
            check exposure: 1 photo
            day or night?: 2 photos

        Done:
          2024-07-13 Lofoten (1 photo not processed)
          2025-07-22 Stetind

        Not processed yet:
          2019 Norwegen

        1 folder with open steps, 2 done, 1 not processed yet.
        """

    Scenario: Nothing open
      Given darktable's library holds these photos:
        | folder             | photo | tags                  |
        | 2025-07-22 Stetind | 6     | photoflow\|class\|day |
      When I run "photoflow status"
      Then it prints:
        """
        No open steps.

        0 folders with open steps, 1 done, 0 not processed yet.
        """

  @darktable-app
  Rule: The status reads darktable's library also while darktable is open

    Scenario: Reading the library of a running darktable
      Given a first film roll whose open step "check exposure" lists two photos and "day or night?" one
      When I run "photoflow status" on the library of the running darktable
      Then it lists the first film roll with "check exposure: 2 photos" and "day or night?: 1 photo"
