Feature: US-25 — Status in the terminal
  As the owner, I get a list of all folders with open steps in the terminal, also without
  darktable running.

  `photoflow status` reads darktable's library — only reads it, also while darktable is open — and
  lists every folder with open steps; `photoflow status --all` also names the folders that are
  done, those the tool has never processed and those left out. A photo counts as processed once
  the tool has given it a class, an open step or a report. I don't use the tool on my old photos:
  photos taken before the date `leave_out_before` in photoflow's configuration are left out, and
  so are photos tagged "photoflow|left out". A photo without a capture date (a stitched panorama)
  counts as taken when its folder's latest photo was. The to-do panel's "leave this film roll
  out" tags a whole film roll. Folders below my photo root are shown by their name there.

  Rule: The status lists the folders with open steps

    Scenario: Open, done and not processed folders
      Given darktable's library holds these photos:
        | folder                  | photo | tags                                                      |
        | 2024-03-02 Dividalen    | 1     | photoflow\|class\|day, photoflow\|open\|check exposure     |
        | 2024-03-02 Dividalen    | 2     | photoflow\|open\|choose a photo classification                             |
        | 2024-03-02 Dividalen    | 3     | photoflow\|open\|choose a photo classification                             |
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
            choose a photo classification: 2 photos

        Done:
          2024-07-13 Lofoten (1 photo not processed)
          2025-07-22 Stetind

        Not processed yet:
          2019 Norwegen

        1 folder with open steps, 2 done, 1 not processed yet, 0 left out.
        """

    Scenario: Nothing open
      Given darktable's library holds these photos:
        | folder             | photo | tags                  |
        | 2025-07-22 Stetind | 6     | photoflow\|class\|day |
      When I run "photoflow status"
      Then it prints:
        """
        No open steps.

        0 folders with open steps, 1 done, 0 not processed yet, 0 left out.
        """

  Rule: Old folders and folders I leave out aren't listed as not processed

    Scenario: Left out by the cut-off date or by a tag
      Given my configuration leaves out photos taken before 2022-01-01
      And darktable's library holds these photos:
        | folder               | photo | taken      | tags                  |
        | 2019 Norwegen        | 1     | 2019-07-01 |                       |
        | 2021-12-31 Silvester | 2     | 2021-12-31 |                       |
        | 2021-12-31 Silvester | 3     | 2022-01-01 |                       |
        | 2019 Norwegen        | 7     |            |                       |
        | 2022-05-08 Slowenien | 4     | 2022-05-08 | photoflow\|left out   |
        | 2023-07-29 Tromsø    | 5     | 2023-07-29 |                       |
        | 2024-03-02 Dividalen | 6     | 2024-03-02 | photoflow\|class\|day |
      When I run "photoflow status --all"
      Then it prints:
        """
        No open steps.

        Done:
          2024-03-02 Dividalen

        Not processed yet:
          2021-12-31 Silvester
          2023-07-29 Tromsø

        Left out:
          2019 Norwegen
          2022-05-08 Slowenien

        0 folders with open steps, 1 done, 2 not processed yet, 2 left out.
        """

  @darktable-app
  Rule: The to-do panel shows left-out film rolls too

    Scenario: Leaving a film roll out in the panel
      Given a folder of three photos
      When I look at the to-do panel and press "leave this film roll out"
      Then it shows the folder as left out
      And photoflow status lists the folder as left out

    Scenario: An old film roll is left out
      Given a folder of three photos
      And photoflow's configuration leaves out photos taken before 2999-01-01
      When I look at the to-do panel
      Then it shows the folder as left out

  @darktable-app
  Rule: The status reads darktable's library also while darktable is open

    Scenario: Reading the library of a running darktable
      Given a first film roll whose open step "check exposure" lists two photos and "choose a photo classification" one
      When I run "photoflow status" on the library of the running darktable
      Then it lists the first film roll with "check exposure: 2 photos" and "choose a photo classification: 1 photo"
