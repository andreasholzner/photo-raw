Feature: US-16 — Optional export step
  As the owner, I export a finished folder with the right print preset without having to know
  which edits already contain sharpening.

  Rule: The preset follows the edit's sharpening
    Scenario Outline: <edit>
      Given a photo whose edit has <modules> switched on
      When the export preset is chosen for it
      Then it is "<preset>"

      Examples:
        | edit                   | modules                | preset         |
        | an old edit            | sharpen                | Fotobuch       |
        | a night edit           | highpass               | Fotobuch       |
        | the tool's edit        | neither                | Fotobuch (neu) |
        | sharpening switched off| sharpen, switched off  | Fotobuch (neu) |

  @darktable-app
  Rule: "Export for print" exports the selected photos, each with its preset
    Scenario: Old and new edits together
      Given a folder with one photo whose edit sharpens and one whose edit doesn't
      When I select both and press "Export for print"
      Then the first is exported with "Fotobuch" and the second with "Fotobuch (neu)"
      And the export module shows "Fotobuch (neu)"

  @darktable-app
  Rule: A manual export that sharpens twice is reported
    Scenario: Old edits exported with the new preset
      Given two photos whose edits sharpen
      When I export them with "Fotobuch (neu)"
      Then darktable shows one message naming both photos

    Scenario: The button's own exports are not reported
      Given a photo whose edit sharpens
      When I press "Export for print"
      Then darktable shows no warning

  @manual
  Rule: The button sits last in the panel with its tooltip

  @manual
  Rule: The warning stays at the top of the panel until I press "OK"

  Rule: photoflow setup colours the warning dark red

    Scenario: My own CSS tweaks stay
      Given a darktable configuration whose user.css has my own rule
      When I run photoflow setup twice
      Then user.css still has my rule
      And it colours photoflow's warning "#af1628" once
      And darktable's preference to read user.css is on

  @manual
  Rule: While the button exports, the lighttable shows only the photos being exported
    So moving the mouse over a photo doesn't change what darktable exports. Afterwards it shows
    what it showed before, with my selection.
